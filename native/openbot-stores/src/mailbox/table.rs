use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};

type KeysOf<T> = fn(&T) -> Vec<&str>;
pub type Taken<T> = Vec<(usize, String, T)>;

pub struct Listing<T> {
    name: &'static str,
    keys_of: KeysOf<T>,
    ids: HashMap<String, Vec<String>>,
}

pub struct Table<T> {
    entries: IndexMap<String, T>,
    listings: Vec<Listing<T>>,
}

fn place_of<T>(entries: &IndexMap<String, T>, ids: &[String], id: &str) -> usize {
    let index = entries.get_index_of(id);
    ids.partition_point(|known| entries.get_index_of(known) < index)
}

impl<T> Listing<T> {
    pub fn new(name: &'static str, keys_of: KeysOf<T>) -> Listing<T> {
        Listing { name, keys_of, ids: HashMap::new() }
    }

    fn append(&mut self, id: &str, entry: &T) {
        for key in (self.keys_of)(entry) {
            self.ids.entry(key.to_string()).or_default().push(id.to_string());
        }
    }

    fn add(&mut self, entries: &IndexMap<String, T>, id: &str) {
        let Some(entry) = entries.get(id) else {
            return;
        };
        for key in (self.keys_of)(entry) {
            let ids = self.ids.entry(key.to_string()).or_default();
            ids.insert(place_of(entries, ids, id), id.to_string());
        }
    }

    fn remove(&mut self, entries: &IndexMap<String, T>, id: &str, entry: &T) {
        for key in (self.keys_of)(entry) {
            let Some(ids) = self.ids.get_mut(key) else {
                continue;
            };
            let place = place_of(entries, ids, id);
            if ids.get(place).is_some_and(|known| known == id) {
                ids.remove(place);
            }
            if ids.is_empty() {
                self.ids.remove(key);
            }
        }
    }

    fn remove_all(&mut self, taken: &Taken<T>, gone: &HashSet<String>) {
        let keys: HashSet<&str> = taken.iter().flat_map(|(_, _, entry)| (self.keys_of)(entry)).collect();
        for key in keys {
            let Some(ids) = self.ids.get_mut(key) else {
                continue;
            };
            ids.retain(|id| !gone.contains(id));
            if ids.is_empty() {
                self.ids.remove(key);
            }
        }
    }

    fn sort(&mut self, entries: &IndexMap<String, T>, keys: &HashSet<String>) {
        for key in keys {
            if let Some(ids) = self.ids.get_mut(key) {
                ids.sort_by_cached_key(|id| entries.get_index_of(id));
            }
        }
    }

    fn return_all(&mut self, entries: &IndexMap<String, T>, returned: &[String]) {
        let mut keys = HashSet::new();
        for (id, entry) in returned.iter().filter_map(|id| Some((id, entries.get(id)?))) {
            self.append(id, entry);
            keys.extend((self.keys_of)(entry).into_iter().map(str::to_string));
        }
        self.sort(entries, &keys);
    }
}

impl<T: Clone> Table<T> {
    pub fn new(listings: Vec<Listing<T>>) -> Table<T> {
        Table { entries: IndexMap::new(), listings }
    }

    pub fn filled_with(mut self, entries: IndexMap<String, T>) -> Table<T> {
        for listing in &mut self.listings {
            listing.ids.clear();
            for (id, entry) in &entries {
                listing.append(id, entry);
            }
        }
        self.entries = entries;
        self
    }

    pub fn entries(&self) -> &IndexMap<String, T> {
        &self.entries
    }

    pub fn get(&self, id: &str) -> Option<&T> {
        self.entries.get(id)
    }

    pub fn ids(&self, listing: &str, key: &str) -> &[String] {
        let listing = self.listings.iter().find(|known| known.name == listing);
        listing.and_then(|listing| listing.ids.get(key)).map_or(&[], Vec::as_slice)
    }

    pub fn keys(&self, listing: &str) -> impl Iterator<Item = &str> {
        let listing = self.listings.iter().find(|known| known.name == listing);
        listing.into_iter().flat_map(|listing| listing.ids.keys().map(String::as_str))
    }

    pub fn listed(&self, listing: &str, key: &str) -> impl DoubleEndedIterator<Item = &T> + use<'_, T> {
        self.ids(listing, key).iter().filter_map(|id| self.entries.get(id))
    }

    pub fn in_order<'k>(&self, ids: impl IntoIterator<Item = &'k str>) -> Vec<&T> {
        let mut places: Vec<usize> = ids.into_iter().filter_map(|id| self.entries.get_index_of(id)).collect();
        places.sort_unstable();
        places.dedup();
        places.into_iter().filter_map(|place| self.entries.get_index(place).map(|(_, entry)| entry)).collect()
    }

    pub fn put(&mut self, id: &str, entry: T) -> Option<T> {
        let old = self.entries.insert(id.to_string(), entry);
        let new = self.entries.get(id);
        for listing in &mut self.listings {
            if let Some((old, new)) = old.as_ref().zip(new) {
                if (listing.keys_of)(old) == (listing.keys_of)(new) {
                    continue;
                }
                listing.remove(&self.entries, id, old);
            }
            listing.add(&self.entries, id);
        }
        old
    }

    pub fn put_at(&mut self, place: usize, id: &str, entry: T) {
        self.take(id);
        self.entries.shift_insert(place.min(self.entries.len()), id.to_string(), entry);
        for listing in &mut self.listings {
            listing.add(&self.entries, id);
        }
    }

    pub fn take(&mut self, id: &str) -> Option<T> {
        let entry = self.entries.get(id)?;
        for listing in &mut self.listings {
            listing.remove(&self.entries, id, entry);
        }
        self.entries.shift_remove(id)
    }

    pub fn take_all(&mut self, ids: &HashSet<String>) -> Taken<T> {
        let mut taken = Vec::new();
        if ids.is_empty() {
            return taken;
        }
        let mut index = 0;
        self.entries.retain(|id, entry| {
            let goes = ids.contains(id);
            if goes {
                taken.push((index, id.clone(), entry.clone()));
            }
            index += 1;
            !goes
        });
        for listing in &mut self.listings {
            listing.remove_all(&taken, ids);
        }
        taken
    }

    pub fn return_all(&mut self, taken: Taken<T>) {
        let ids: Vec<String> = taken.iter().map(|(_, id, _)| id.clone()).collect();
        let mut kept = std::mem::take(&mut self.entries).into_iter();
        for (index, id, entry) in taken {
            let before = index.saturating_sub(self.entries.len());
            self.entries.extend(kept.by_ref().take(before));
            self.entries.insert(id, entry);
        }
        self.entries.extend(kept);
        for listing in &mut self.listings {
            listing.return_all(&self.entries, &ids);
        }
    }

    pub fn stale_listings(&self) -> Vec<&'static str> {
        let is_stale = |listing: &&Listing<T>| {
            let mut new = Listing::new(listing.name, listing.keys_of);
            for (id, entry) in &self.entries {
                new.append(id, entry);
            }
            new.ids != listing.ids
        };
        self.listings.iter().filter(is_stale).map(|listing| listing.name).collect()
    }
}
