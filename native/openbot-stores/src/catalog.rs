use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

struct Catalog {
    texts: HashMap<String, String>,
}

impl Catalog {
    fn parse(source: &str) -> Catalog {
        let entries: Value = serde_json::from_str(source).unwrap_or(Value::Null);
        let texts = entries
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, entry)| {
                let lines: Vec<&str> =
                    entry.get("lines").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                (name.clone(), lines.join("\n"))
            })
            .collect();
        Catalog { texts }
    }

    fn text(&self, name: &str, fragments: &[&str]) -> String {
        let mut text = self.texts.get(name).unwrap_or_else(|| panic!("Unknown SQL text {name}")).clone();
        for (index, fragment) in fragments.iter().enumerate() {
            text = text.replace(&format!("@{{{index}}}"), fragment);
        }
        text
    }
}

pub fn query(name: &str, fragments: &[&str]) -> String {
    static QUERIES: OnceLock<Catalog> = OnceLock::new();
    QUERIES.get_or_init(|| Catalog::parse(include_str!("../../openbot-native/queries.json"))).text(name, fragments)
}

pub fn mutation(name: &str, fragments: &[&str]) -> String {
    static MUTATIONS: OnceLock<Catalog> = OnceLock::new();
    MUTATIONS.get_or_init(|| Catalog::parse(include_str!("../../openbot-native/mutations.json"))).text(name, fragments)
}

pub fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}
