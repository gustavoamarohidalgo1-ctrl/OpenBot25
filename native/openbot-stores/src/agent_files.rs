use crate::agent_profiles::{Agent, avatar, check_id, is_generated_id, is_uuid, legacy_id, same_agent, text};
use crate::args::{Args, reply};
use crate::failure::{Failure, Outcome};
use crate::lone_surrogates::stored_json;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, DirEntry, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

const STAGE: &str = ".openbot-stage";
const PENDING: &str = ".pending";
const RENAME_WAITS: [u64; 10] = [10, 50, 100, 250, 500, 1000, 1000, 2000, 2000, 3000];
const REMOVE_TRIES: u64 = 10;
const REMOVE_WAIT: u64 = 150;
const HELD: [&str; 5] = ["EBUSY", "EMFILE", "ENFILE", "ENOTEMPTY", "EPERM"];
const NOT_EMPTY: [&str; 3] = ["EEXIST", "ENOTEMPTY", "EPERM"];
const PROTECTED: [&str; 2] = ["EACCES", "EPERM"];
const OPEN_ELSEWHERE: &[&str] = if cfg!(windows) { &["EPERM", "EACCES", "EBUSY"] } else { &[] };

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folders {
    pub agents: PathBuf,
    pub avatars: PathBuf,
    pub legacy: PathBuf,
    pub duplications: PathBuf,
    pub creations: PathBuf,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub operation_id: String,
    pub source_agent_id: String,
}

#[derive(Serialize)]
struct Warning {
    message: &'static str,
    error: Option<String>,
}

impl Warning {
    fn new(message: &'static str, failure: &Failure) -> Warning {
        let error = failure.to_value().get("message").and_then(Value::as_str).map(str::to_string);
        Warning { message, error }
    }
}

fn at<'a>(syscall: &'static str, path: &'a Path) -> impl Fn(io::Error) -> Failure + 'a {
    move |error| Failure::file(&error, syscall, path)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    PathBuf::from(name)
}

fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(plain.pop()),
            part => plain.push(part),
        }
    }
    plain
}

fn rebased(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let (path, from) = (plain(path), plain(from));
    path.strip_prefix(from).ok().map(|rest| if rest.as_os_str().is_empty() { to.into() } else { to.join(rest) })
}

fn relative(from: &Path, to: &Path) -> PathBuf {
    let shared = from.components().zip(to.components()).take_while(|(from, to)| from == to).count();
    let up = from.components().skip(shared).map(|_| Component::ParentDir);
    let path: PathBuf = up.chain(to.components().skip(shared)).collect();
    if path.as_os_str().is_empty() { ".".into() } else { path }
}

fn real(path: &Path) -> io::Result<PathBuf> {
    let real = fs::canonicalize(path)?;
    let short = real.to_str().filter(|_| cfg!(windows)).and_then(|text| text.strip_prefix(r"\\?\"));
    Ok(short.map_or(real.clone(), PathBuf::from))
}

fn entries(folder: &Path) -> Outcome<Vec<DirEntry>> {
    let failed = at("scandir", folder);
    let mut entries = fs::read_dir(folder).and_then(Iterator::collect::<io::Result<Vec<_>>>).map_err(failed)?;
    entries.sort_by_key(DirEntry::file_name);
    Ok(entries)
}

fn details(path: &Path) -> Outcome<Metadata> {
    fs::symlink_metadata(path).map_err(at("lstat", path))
}

fn make_folder(path: &Path) -> Outcome<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path).map_err(at("mkdir", path))
}

fn write_new(path: &Path, content: &str) -> Outcome<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).and_then(|mut file| file.write_all(content.as_bytes())).map_err(at("open", path))
}

fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path).or_else(|error| {
        let removed_link = cfg!(windows) && fs::remove_dir(path).is_ok();
        if removed_link { Ok(()) } else { Err(error) }
    })
}

fn remove_folder(path: &Path) -> Outcome<()> {
    let attempt = || fs::remove_dir(path).map_err(at("rmdir", path));
    attempt().or_else(|failure| {
        if !failure.has_code(&NOT_EMPTY) {
            return Err(failure);
        }
        remove_all(&entries(path)?.iter().map(DirEntry::path).collect::<Vec<_>>())?;
        attempt()
    })
}

fn remove(path: &Path) -> Outcome<()> {
    let removed = details(path).and_then(|found| {
        if found.is_dir() { remove_folder(path) } else { remove_file(path).map_err(at("unlink", path)) }
    });
    removed.or_else(|failure| if failure.is_missing_file() { Ok(()) } else { Err(failure) })
}

fn remove_all(paths: &[PathBuf]) -> Outcome<()> {
    let removals: Vec<Outcome<()>> = paths.iter().map(|path| remove(path)).collect();
    removals.into_iter().collect()
}

fn patiently(waits: impl IntoIterator<Item = u64>, codes: &[&str], work: impl Fn() -> Outcome<()>) -> Outcome<()> {
    for wait in waits {
        match work() {
            Err(failure) if failure.has_code(codes) => sleep(Duration::from_millis(wait)),
            finished => return finished,
        }
    }
    work()
}

#[cfg(unix)]
fn unlock(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let details = match fs::symlink_metadata(path) {
        Ok(details) if details.is_dir() => details,
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => return Ok(()),
    };
    let mode = details.permissions().mode();
    if mode & 0o700 != 0o700 {
        fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o700))?;
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            unlock(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn unlock(_path: &Path) -> io::Result<()> {
    Err(ErrorKind::PermissionDenied.into())
}

fn remove_protected(path: &Path) -> Outcome<()> {
    let attempt = || patiently((1..=REMOVE_TRIES).map(|number| number * REMOVE_WAIT), &HELD, || remove(path));
    attempt().or_else(|failure| {
        if !failure.has_code(&PROTECTED) || unlock(path).is_err() {
            return Err(failure);
        }
        attempt()
    })
}

fn rename_held(from: &Path, to: &Path) -> Outcome<()> {
    patiently(RENAME_WAITS, OPEN_ELSEWHERE, || fs::rename(from, to).map_err(at("rename", from)))
}

#[cfg(unix)]
fn stamp(details: &Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    let modified = (details.mtime(), details.mtime_nsec());
    let changed = (details.ctime(), details.ctime_nsec());
    format!("{}\0{}\0{modified:?}\0{changed:?}\0", details.mode(), details.size())
}

#[cfg(windows)]
fn stamp(details: &Metadata) -> String {
    use std::os::windows::fs::MetadataExt;
    let times = (details.last_write_time(), details.creation_time());
    format!("{}\0{}\0{times:?}\0", details.file_attributes(), details.file_size())
}

fn tree_fingerprint(folder: &Path, hash: &mut Sha256) -> Outcome<()> {
    for entry in entries(folder)? {
        let path = entry.path();
        let details = details(&path)?;
        hash.update(format!("{}\0{}", path.to_string_lossy(), stamp(&details)));
        if details.is_symlink() {
            let target = fs::read_link(&path).map_err(at("readlink", &path))?;
            hash.update(format!("link\0{}\0", target.to_string_lossy()));
        } else if details.is_dir() {
            tree_fingerprint(&path, hash)?;
        } else {
            hash.update(if details.is_file() { "file\0" } else { "other\0" });
        }
    }
    Ok(())
}

fn picture_fingerprint(path: Option<&Path>) -> Outcome<Option<(fs::Permissions, Vec<u8>)>> {
    let read = |path: &Path| Ok((details(path)?.permissions(), fs::read(path).map_err(at("open", path))?));
    path.map(read).transpose()
}

fn copy_file(from: &Path, to: &Path) -> Outcome<()> {
    let copy = || {
        let mut source = File::open(from)?;
        let mut target = OpenOptions::new().write(true).create_new(true).open(to)?;
        let mut part = vec![0; 1 << 18];
        loop {
            let size = source.read(&mut part)?;
            if size == 0 {
                return fs::set_permissions(to, source.metadata()?.permissions());
            }
            target.write_all(&part[..size])?;
        }
    };
    copy().map_err(at("copyfile", from))
}

#[cfg(unix)]
fn make_link(target: &Path, path: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

#[cfg(windows)]
fn make_link(target: &Path, path: &Path) -> io::Result<()> {
    if path.parent().is_some_and(|folder| folder.join(target).is_dir()) {
        return std::os::windows::fs::symlink_dir(target, path);
    }
    std::os::windows::fs::symlink_file(target, path)
}

fn special_file(details: &Metadata, to: &Path) -> Failure {
    #[cfg(unix)]
    let is_socket = std::os::unix::fs::FileTypeExt::is_socket(&details.file_type());
    #[cfg(not(unix))]
    let is_socket = details.is_file();
    let kind = if is_socket { "socket file" } else { "FIFO pipe" };
    let to = to.to_string_lossy();
    Failure::message(format!("Cannot copy a {kind}: cp returned EINVAL (cannot copy a {kind}: {to}) {to}"))
}

fn copy_link(from: &Path, to: &Path) -> Outcome<()> {
    let target = fs::read_link(from).map_err(at("readlink", from))?;
    make_link(&target, to).map_err(at("symlink", to))
}

fn copy_tree(from: &Path, to: &Path, folder_links: &mut Vec<PathBuf>) -> Outcome<()> {
    let folder = details(from)?;
    if folder.is_symlink() {
        return copy_link(from, to);
    }
    fs::create_dir(to).map_err(at("mkdir", to))?;
    for entry in entries(from)? {
        let (path, copy) = (entry.path(), to.join(entry.file_name()));
        let details = details(&path)?;
        if details.is_symlink() && cfg!(windows) && path.is_dir() {
            folder_links.push(path);
        } else if details.is_symlink() {
            copy_link(&path, &copy)?;
        } else if details.is_dir() {
            copy_tree(&path, &copy, folder_links)?;
        } else if details.is_file() {
            copy_file(&path, &copy)?;
        } else {
            return Err(special_file(&details, &copy));
        }
    }
    fs::set_permissions(to, folder.permissions()).map_err(at("chmod", to))
}

struct Relocation<'a> {
    source: &'a Path,
    real_source: PathBuf,
    target: &'a Path,
}

impl Relocation<'_> {
    fn end_of(&self, link: &Path, target: &Path) -> (PathBuf, Option<PathBuf>) {
        let end = plain(&link.parent().unwrap_or(link).join(target));
        let moved = match real(&end) {
            Ok(real_end) => rebased(&real_end, &self.real_source, self.target),
            Err(_) => rebased(&end, self.source, self.target),
        };
        (end, moved)
    }

    fn link_text(&self, link: &Path, target: &Path, moved: &Path) -> PathBuf {
        if target.is_absolute() {
            return moved.to_path_buf();
        }
        let link = rebased(link, self.source, self.target).unwrap_or_default();
        relative(link.parent().unwrap_or(&link), moved)
    }

    fn rewrite_links(&self, stage: &Path, source: &Path) -> Outcome<()> {
        for entry in entries(stage)? {
            let (staged, original) = (entry.path(), source.join(entry.file_name()));
            let details = details(&staged)?;
            if details.is_dir() {
                self.rewrite_links(&staged, &original)?;
            } else if details.is_symlink() {
                let target = fs::read_link(&staged).map_err(at("readlink", &staged))?;
                if let (_, Some(moved)) = self.end_of(&original, &target) {
                    let link = self.link_text(&original, &target, &moved);
                    let replace = || fs::remove_file(&staged).and_then(|()| make_link(&link, &staged));
                    replace().map_err(at("symlink", &staged))?;
                }
            }
        }
        Ok(())
    }

    fn folder_link(&self, link: &Path, stage: &Path) -> Outcome {
        let target = fs::read_link(link).map_err(at("readlink", link))?;
        let (end, moved) = self.end_of(link, &target);
        let text = moved.as_ref().map_or(target.clone(), |moved| self.link_text(link, &target, moved));
        let path = rebased(link, self.source, stage);
        Ok(json!({ "path": path, "target": text, "folder": moved.unwrap_or(end) }))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Duplicate {
    id: String,
    source: PathBuf,
    target: PathBuf,
    avatar: Option<PathBuf>,
}

impl Folders {
    pub fn duplication(&self, id: &str) -> PathBuf {
        self.duplications.join(format!("{id}{PENDING}"))
    }

    fn stage_duplicate(&self, copy: &Duplicate, marker: &Marker) -> Outcome {
        let fingerprints = |picture: Option<&Path>| {
            let mut hash = Sha256::new();
            tree_fingerprint(&copy.source, &mut hash)?;
            picture_fingerprint(picture).map(|picture| (hash.finalize(), picture))
        };
        let avatar = copy.avatar.as_deref();
        let before = fingerprints(avatar)?;
        write_new(&self.duplication(&copy.id), &format!("{}\n", serde_json::to_string(marker)?))?;
        let stage = with_suffix(&copy.target, STAGE);
        let mut folder_links = Vec::new();
        copy_tree(&copy.source, &stage, &mut folder_links)?;
        let avatar_stage = self.avatars.join(format!("{}{STAGE}", copy.id));
        let staged_avatar = avatar.map(|path| avatar_stage.join(path.file_name().unwrap_or_default()));
        if let Some((avatar, staged)) = avatar.zip(staged_avatar.as_deref()) {
            make_folder(&avatar_stage)?;
            copy_file(avatar, staged)?;
        }
        if fingerprints(avatar)? != before || picture_fingerprint(staged_avatar.as_deref())? != before.1 {
            return Err(Failure::text("error.agent.changedWhileDuplicating"));
        }
        let real_source = real(&copy.source).map_err(at("realpath", &copy.source))?;
        let relocation = Relocation { source: &copy.source, real_source, target: &copy.target };
        relocation.rewrite_links(&stage, &copy.source)?;
        reply(folder_links.iter().map(|link| relocation.folder_link(link, &stage)).collect::<Outcome<Vec<_>>>()?)
    }

    fn place_duplicate(&self, copy: &Duplicate) -> Outcome<()> {
        rename_held(&with_suffix(&copy.target, STAGE), &copy.target)?;
        let avatars = self.avatars.join(&copy.id);
        if copy.avatar.is_some() { rename_held(&with_suffix(&avatars, STAGE), &avatars) } else { Ok(()) }
    }

    fn discard_duplicate(&self, copy: &Duplicate) -> Outcome<()> {
        let avatars = self.avatars.join(&copy.id);
        let stages = [with_suffix(&copy.target, STAGE), with_suffix(&avatars, STAGE)];
        remove_all(&[&stages[..], &[copy.target.clone(), avatars, self.duplication(&copy.id)]].concat())
    }

    fn delete(&self, id: &str, ids: &[&str]) -> Outcome<()> {
        check_id(id)?;
        for path in [self.avatars.join(id), self.agents.join(id)] {
            remove_protected(&path)?;
            remove_protected(&with_suffix(&path, STAGE))?;
        }
        remove(&self.duplication(id))?;
        remove_protected(&self.legacy.join(id))?;
        if let Some(legacy) = unclaimed_legacy_id(id, ids) {
            remove_protected(&self.avatars.join(&legacy))?;
            remove_protected(&self.legacy.join(&legacy))?;
        }
        Ok(())
    }

    fn pending_duplications(&self, ids: &[&str]) -> Outcome<Vec<Value>> {
        let mut found = Vec::new();
        for entry in entries(&self.duplications)?.iter().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file())) {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = file.strip_suffix(PENDING).filter(|id| is_generated_id(id)) else {
                continue;
            };
            let agent_id = same_agent(ids, id);
            found.push(json!({ "id": id, "agentId": agent_id, "marker": self.marker(id, ids) }));
        }
        Ok(found)
    }

    pub fn marker(&self, id: &str, ids: &[&str]) -> Option<Marker> {
        let content = fs::read(self.duplication(id)).ok()?;
        let stored = stored_json(&String::from_utf8_lossy(&content)).ok()?;
        let source = stored.get("sourceAgentId").filter(|id| !id.is_null()).or_else(|| stored.get("sourceBotId"));
        let source = source.and_then(Value::as_str).filter(|id| !id.is_empty())?;
        let operation_id = stored.get("operationId").and_then(Value::as_str).filter(|id| is_uuid(id))?;
        let source_agent_id = same_agent(ids, source).unwrap_or(source).to_string();
        Some(Marker { operation_id: operation_id.to_string(), source_agent_id })
    }

    fn remove_duplicate(&self, id: &str, agent_id: &str) -> Outcome<()> {
        let roots = [&self.agents, &self.legacy, &self.avatars];
        let copies = roots.iter().flat_map(|root| [root.join(id), root.join(agent_id)]);
        let paths = copies.flat_map(|path| [with_suffix(&path, STAGE), path]);
        remove_all(&paths.chain([self.duplication(id)]).collect::<Vec<_>>())
    }

    fn begin_creation(&self, agent_id: &str, operation_id: &str) -> Outcome<()> {
        if !is_generated_id(agent_id) || !is_uuid(operation_id) {
            return Err(Failure::message("Invalid profile creation identity."));
        }
        make_folder(&self.creations)?;
        write_new(&self.creations.join(format!("{agent_id}.{operation_id}{PENDING}")), "")
    }

    fn pending_creations(&self) -> Outcome<Vec<Value>> {
        make_folder(&self.creations)?;
        let entries = entries(&self.creations)?;
        let creation = |entry: &DirEntry| {
            let file = entry.file_name().into_string().ok()?;
            let (agent_id, operation_id) = file.strip_suffix(PENDING)?.split_once('.')?;
            let valid = is_generated_id(agent_id) && is_uuid(operation_id) && entry.file_type().ok()?.is_file();
            valid.then(|| json!({ "agentId": agent_id, "operationId": operation_id, "file": file }))
        };
        Ok(entries.iter().filter_map(creation).collect())
    }

    fn end_creation(&self, file: &str, unfinished_agent_id: Option<&str>) -> Outcome<()> {
        if let Some(id) = unfinished_agent_id {
            remove(&self.agents.join(id))?;
        }
        remove(&self.creations.join(file))
    }
}

fn unclaimed_legacy_id(id: &str, ids: &[&str]) -> Option<String> {
    Some(legacy_id(id)).filter(|legacy| legacy == id || !ids.contains(&legacy.as_str()))
}

fn is_application_workspace(path: &str, id: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']);
    let (name, folder) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    match folder {
        "Agents" => name == id,
        "Bots" => name == id || name == legacy_id(id),
        _ => false,
    }
}

fn moved_folder(folder: &str, from: &str, to: &Path) -> PathBuf {
    if let Some(path) = rebased(Path::new(folder), Path::new(from), to) {
        return path;
    }
    let parts = |path: &str| -> Vec<String> {
        let mut parts: Vec<String> = path.split(['/', '\\']).map(str::to_string).collect();
        let mut index = 0;
        parts.retain(|part| {
            index += 1;
            !part.is_empty() || index == 1
        });
        parts
    };
    match parts(folder).strip_prefix(parts(from).as_slice()) {
        Some(rest) if !rest.is_empty() => to.join(rest.iter().collect::<PathBuf>()),
        _ => folder.into(),
    }
}

struct Startup<'a> {
    folders: &'a Folders,
    ids: &'a [&'a str],
    warnings: Vec<Warning>,
}

impl Startup<'_> {
    fn is_folder(&mut self, path: &Path) -> Option<bool> {
        match details(path) {
            Ok(details) => Some(details.is_dir()),
            Err(failure) => {
                let message = "Could not check an agent directory during startup reconciliation.";
                self.warnings.push(Warning::new(message, &failure));
                None
            }
        }
    }

    fn rename(&mut self, from: &Path, to: &Path, message: &'static str) -> bool {
        let renamed = fs::rename(from, to).map_err(at("rename", from));
        if let Err(failure) = &renamed {
            self.warnings.push(Warning::new(message, failure));
        }
        renamed.is_ok()
    }

    fn move_workspace(&mut self, agent: &mut Agent) -> bool {
        let id = text(agent, "id");
        let Some(legacy) = unclaimed_legacy_id(id, self.ids) else {
            return false;
        };
        let (target, legacy) = (self.folders.agents.join(id), self.folders.legacy.join(legacy));
        if target == legacy {
            return false;
        }
        let message = "Could not move an agent workspace to its new directory.";
        let path = match (self.is_folder(&target), self.is_folder(&legacy)) {
            (Some(false), Some(true)) if self.rename(&legacy, &target, message) => target,
            (Some(false), Some(true)) => legacy,
            (Some(true), Some(false)) => target,
            _ => return false,
        };
        set_workspace(agent, &path)
    }

    fn rebase_workspace(&mut self, agent: &mut Agent) -> bool {
        let (id, workspace) = (text(agent, "id"), text(agent, "workspacePath").to_string());
        let path = Path::new(&workspace);
        let home = self.folders.agents.parent().unwrap_or(&self.folders.agents);
        let is_missing_folder = details(path).is_err_and(|failure| failure.is_missing_file());
        if !is_application_workspace(&workspace, id) || rebased(path, home, home).is_some() || !is_missing_folder {
            return false;
        }
        let target = self.folders.agents.join(id);
        if let Err(failure) = make_folder(&target) {
            let message = "Could not create the workspace of an agent from another computer.";
            self.warnings.push(Warning::new(message, &failure));
        }
        let message = "An agent workspace path from another computer was changed to this computer.";
        self.warnings.push(Warning { message, error: None });
        if let Some(folders) = agent.get_mut("excludedFolders").and_then(Value::as_array_mut) {
            for folder in folders {
                *folder = json!(moved_folder(folder.as_str().unwrap_or(""), &workspace, &target));
            }
        }
        set_workspace(agent, &target)
    }

    fn move_avatar(&mut self, agent: &Agent) -> Outcome<()> {
        let id = text(agent, "id");
        let Some(legacy) = unclaimed_legacy_id(id, self.ids).filter(|legacy| legacy != id) else {
            return Ok(());
        };
        let message = "Could not move an uploaded agent avatar to its new directory.";
        let (folder, legacy) = (self.folders.avatars.join(id), self.folders.avatars.join(legacy));
        if self.is_folder(&legacy) != Some(true) {
            return Ok(());
        }
        match self.is_folder(&folder) {
            Some(true) => {
                let picture = avatar(agent, &self.folders.avatars)?.map(|avatar| avatar.path);
                let name = picture.as_ref().and_then(|path| path.file_name());
                if let Some((path, name)) = picture.as_ref().zip(name).filter(|(path, _)| !path.is_file()) {
                    self.rename(&legacy.join(name), path, message);
                }
            }
            Some(false) => drop(self.rename(&legacy, &folder, message)),
            None => {}
        }
        Ok(())
    }
}

fn set_workspace(agent: &mut Agent, path: &Path) -> bool {
    let path = json!(path);
    agent.insert("workspacePath".to_string(), path.clone()) != Some(path)
}

fn reconcile(folders: &Folders, mut agents: Vec<Agent>) -> Outcome {
    let ids: Vec<String> = agents.iter().map(|agent| text(agent, "id").to_string()).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut startup = Startup { folders, ids: &ids, warnings: Vec::new() };
    let mut moved = false;
    for agent in &mut agents {
        moved |= startup.move_workspace(agent);
        moved |= startup.rebase_workspace(agent);
        startup.move_avatar(agent)?;
    }
    Ok(json!({ "agents": agents, "moved": moved, "warnings": startup.warnings }))
}

fn clear_legacy_root(folders: &Folders) -> Vec<Warning> {
    let root = &folders.legacy;
    let names: Vec<PathBuf> = match entries(root) {
        Ok(entries) => entries.iter().map(DirEntry::path).collect(),
        Err(failure) if failure.is_missing_file() => return Vec::new(),
        Err(failure) => return vec![Warning::new("Could not read the legacy workspace root.", &failure)],
    };
    let (stages, kept): (Vec<_>, Vec<_>) =
        names.into_iter().partition(|path| path.to_string_lossy().ends_with(STAGE));
    let unfinished = "Could not remove an unfinished copy under the legacy workspace root.";
    let mut warnings: Vec<Warning> = stages
        .iter()
        .filter_map(|path| remove(path).err().map(|failure| Warning::new(unfinished, &failure)))
        .collect();
    if kept.is_empty()
        && let Err(failure) = fs::remove_dir(root).map_err(at("rmdir", root))
    {
        warnings.push(Warning::new("Could not remove the legacy workspace root.", &failure));
    }
    warnings
}

pub fn moved_folders(agent: &mut Agent, from: &Path) {
    let to = PathBuf::from(text(agent, "workspacePath"));
    for folder in agent.get_mut("excludedFolders").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(moved) = rebased(Path::new(folder.as_str().unwrap_or("")), from, &to) {
            *folder = json!(moved);
        }
    }
}

pub fn run(name: &str, args: &Args) -> Outcome {
    let folders: Folders = args.parse(0)?;
    match name {
        "stageDuplicate" => folders.stage_duplicate(&args.parse(1)?, &args.parse(2)?),
        "placeDuplicate" => reply(folders.place_duplicate(&args.parse(1)?)?),
        "discardDuplicate" => reply(folders.discard_duplicate(&args.parse(1)?)?),
        "pendingDuplications" => reply(folders.pending_duplications(&args.texts(1)?)?),
        "removeDuplicate" => reply(folders.remove_duplicate(args.text(1)?, args.text(2)?)?),
        "beginCreation" => reply(folders.begin_creation(args.text(1)?, args.text(2)?)?),
        "pendingCreations" => reply(folders.pending_creations()?),
        "endCreation" => reply(folders.end_creation(args.text(1)?, args.optional_text(2)?)?),
        "deleteFiles" => reply(folders.delete(args.text(1)?, &args.texts(2)?)?),
        "reconcile" => reconcile(&folders, args.parse(1)?),
        "clearLegacyRoot" => reply(clear_legacy_root(&folders)),
        _ => Err(Failure::unknown(name)),
    }
}
