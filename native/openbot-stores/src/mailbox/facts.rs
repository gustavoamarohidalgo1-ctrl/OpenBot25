use super::Mailbox;
use crate::args::Args;
use crate::failure::Outcome;
use indexmap::IndexSet;
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

type Pair = (String, String);

#[derive(Default, Deserialize)]
#[serde(default)]
struct Given {
    lanes: Vec<(String, String, bool)>,
    tasks: Vec<(String, String, bool)>,
}

#[derive(Default)]
struct Answers {
    known: HashMap<Pair, bool>,
    needed: RefCell<IndexSet<Pair>>,
}

impl Answers {
    fn new(given: Vec<(String, String, bool)>) -> Answers {
        let known = given.into_iter().map(|(agent, item, answer)| ((agent, item), answer)).collect();
        Answers { known, needed: RefCell::default() }
    }

    fn get(&self, agent_id: &str, item_id: &str, otherwise: bool) -> bool {
        let pair = (agent_id.to_string(), item_id.to_string());
        match self.known.get(&pair) {
            Some(answer) => *answer,
            None => {
                self.needed.borrow_mut().insert(pair);
                otherwise
            }
        }
    }

    fn needs(&self) -> Vec<Pair> {
        self.needed.borrow().iter().cloned().collect()
    }
}

#[derive(Default)]
pub struct Facts {
    lanes: Answers,
    tasks: Answers,
}

impl Facts {
    fn read(args: &Args, index: usize) -> Outcome<Facts> {
        if args.is_missing(index) {
            return Ok(Facts::default());
        }
        let given: Given = args.parse(index)?;
        Ok(Facts { lanes: Answers::new(given.lanes), tasks: Answers::new(given.tasks) })
    }

    pub fn in_messaging_lane(&self, agent_id: &str, link_id: &str) -> bool {
        self.lanes.get(agent_id, link_id, true)
    }

    pub fn runs_in_provider(&self, agent_id: &str, task_id: &str) -> bool {
        self.tasks.get(agent_id, task_id, false)
    }

    pub fn are_complete(&self) -> bool {
        self.lanes.needed.borrow().is_empty() && self.tasks.needed.borrow().is_empty()
    }
}

pub fn round(mailbox: &mut Mailbox, args: &Args, work: impl FnOnce(&mut Mailbox, &Facts) -> Outcome) -> Outcome {
    let facts = Facts::read(args, 1)?;
    let answer = work(mailbox, &facts);
    if !facts.are_complete() {
        return Ok(json!({ "needs": { "lanes": facts.lanes.needs(), "tasks": facts.tasks.needs() } }));
    }
    answer.map(|answer| Value::Object([("answer".to_string(), answer)].into_iter().collect()))
}
