use crate::args::Args;
use crate::catalog::{mutation, query};
use crate::failure::{Failure, Outcome};
use crate::orchestration::transaction;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

const REASON: &str = "mcpServer";
const REMOTE_MOVES: [(&str, &str, &str); 6] = [
    ("canva", "https://mcp.canva.com/mcp", "https://mcp.canva.com/mcp"),
    ("linear", "https://mcp.linear.app/sse", "https://mcp.linear.app/mcp"),
    ("notion", "https://mcp.notion.com/mcp", "https://mcp.notion.com/mcp"),
    ("figma", "https://mcp.figma.com/mcp", "https://mcp.figma.com/mcp"),
    ("sentry", "https://mcp.sentry.dev/mcp", "https://mcp.sentry.dev/mcp"),
    ("stripe", "https://mcp.stripe.com", "https://mcp.stripe.com"),
];
const PIN_MOVES: [(&str, &[&str], &[&str]); 1] =
    [("apple-apps", &["-y", "mcp-icloud@2.1.3"], &["-y", "mcp-icloud@2.1.4"])];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Server {
    id: String,
    name: String,
    transport: String,
    enabled: bool,
    command: String,
    working_directory: String,
    url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Save {
    server: Server,
    lists: [String; 4],
    is_new: bool,
    name_reserved: bool,
    limit: i64,
    now: String,
}

fn number(db: &Connection, name: &str, column: &str) -> Outcome<i64> {
    Ok(db.prepare_cached(&query(name, &[]))?.query_row([], |row| row.get(column))?)
}

fn position_of(db: &Connection, id: &str) -> Outcome<i64> {
    let stored = db
        .prepare_cached(&query("mcpServerStore.positionOf", &[]))?
        .query_row([id], |row| row.get("position"))
        .optional()?;
    stored.map_or_else(|| number(db, "mcpServerStore.nextPosition", "position"), Ok)
}

fn save(db: &Connection, input: &Save) -> Outcome {
    let Save { server, lists: [args, env, env_passthrough, headers], is_new, name_reserved, limit, now } = input;
    transaction(db, |db| {
        if *is_new && number(db, "mcpServerStore.count", "count")? >= *limit {
            return Err(Failure::text_with("error.backend.mcpServerLimit", json!({ "limit": limit })).because(REASON));
        }
        let own_id = (!is_new).then_some(&server.id);
        let taken = *name_reserved
            || db.prepare_cached(&query("mcpServerStore.nameTaken", &[]))?.exists(params![server.name, own_id])?;
        if taken {
            let params = json!({ "name": server.name });
            return Err(Failure::text_with("error.backend.mcpServerNameTaken", params).because(REASON));
        }
        db.prepare_cached(&mutation("mcpServerStore.upsertMcpServers", &[]))?.execute(params![
            server.id,
            server.name,
            server.transport,
            server.enabled,
            server.command,
            args,
            env,
            env_passthrough,
            server.working_directory,
            server.url,
            headers,
            position_of(db, &server.id)?,
            now,
            now
        ])?;
        Ok(Value::Null)
    })
}

fn has_args(stored: &str, expected: &[&str]) -> bool {
    serde_json::from_str::<Value>(stored).is_ok_and(|stored| stored == json!(expected))
}

fn migrate_catalog_rows(db: &Connection, now: &str) -> Outcome {
    transaction(db, |db| {
        let rows: Vec<[Option<String>; 5]> = db
            .prepare_cached(&query("mcpServerStore.migrateCatalogRows", &[]))?
            .query_map([], |row| {
                Ok(["mcp_server_id", "name", "transport", "command", "args_json"].map(|column| row.get(column).ok()))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut moved = 0;
        for row in &rows {
            let [Some(id), Some(name), Some(transport), Some(command), Some(args)] = row else {
                continue;
            };
            if transport != "stdio" || command != "npx" {
                continue;
            }
            let pin = PIN_MOVES.iter().find(|(pinned, earlier, _)| pinned == name && has_args(args, earlier));
            let remote = REMOTE_MOVES
                .iter()
                .find(|(remote, from, _)| remote == name && has_args(args, &["-y", "mcp-remote@latest", from]));
            moved += match (pin, remote) {
                (Some((_, _, current)), _) => db
                    .prepare_cached(&mutation("mcpServerStore.updateMcpServersForMigrateCatalogRows", &[]))?
                    .execute(params![serde_json::to_string(current)?, now, id])?,
                (None, Some((_, _, url))) => db
                    .prepare_cached(&mutation("mcpServerStore.switchServerToHttp", &[]))?
                    .execute([url, now, id.as_str()])?,
                (None, None) => 0,
            };
        }
        Ok(json!(moved))
    })
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "save" => save(db, &args.parse(0)?),
        "remove" => {
            db.prepare_cached(&mutation("mcpServerStore.deleteMcpServers", &[]))?.execute([args.text(0)?])?;
            Ok(Value::Null)
        }
        "setEnabled" => {
            db.prepare_cached(&mutation("mcpServerStore.updateMcpServers", &[]))?.execute(params![
                args.flag(1)?,
                args.text(2)?,
                args.text(0)?
            ])?;
            Ok(Value::Null)
        }
        "migrateCatalogRows" => migrate_catalog_rows(db, args.text(0)?),
        _ => Err(Failure::unknown(name)),
    }
}
