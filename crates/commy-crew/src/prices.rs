use crate::openrouter::http;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const PRIVATE_LIST_PATH: &str = "/endpoints/zdr";
const TYPICAL_WORDS_IN: f64 = 900.0;
const TYPICAL_WORDS_OUT: f64 = 250.0;
const MAX_LIST_BYTES: usize = 16 * 1024 * 1024;
const LIST_WAIT: Duration = Duration::from_secs(6);
const GOOD_FOR: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

type List = HashMap<String, f64>;

#[derive(Default)]
struct Known {
    list: List,
    ask_again: Option<Instant>,
}

#[derive(Default)]
pub struct Prices {
    known: Mutex<Known>,
}

impl Prices {
    pub async fn of_a_thousand_answers(&self, api: &str) -> List {
        if !self.take_the_turn() {
            return self.list();
        }
        match fetch(api).await {
            Some(list) => {
                let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
                known.ask_again = Some(Instant::now() + GOOD_FOR);
                known.list = list;
                known.list.clone()
            }
            None => self.list(),
        }
    }

    fn list(&self) -> List {
        self.known.lock().unwrap_or_else(PoisonError::into_inner).list.clone()
    }

    fn take_the_turn(&self) -> bool {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let due = known.ask_again.is_none_or(|at| now >= at);
        if due {
            known.ask_again = Some(now + RETRY_AFTER);
        }
        due
    }
}

async fn fetch(api: &str) -> Option<List> {
    let mut response = http().ok()?.get(format!("{api}{PRIVATE_LIST_PATH}")).timeout(LIST_WAIT).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > MAX_LIST_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(read(&serde_json::from_slice(&bytes).ok()?)).filter(|list| !list.is_empty())
}

fn read(body: &Value) -> List {
    let mut list = List::new();
    for offer in body.get("data").and_then(Value::as_array).into_iter().flatten() {
        let price = |name: &str| offer.pointer(&format!("/pricing/{name}")).and_then(Value::as_str)?.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0);
        let everyday = offer.get("service_tier").is_none_or(Value::is_null);
        let (Some(model), Some(sent), Some(said)) = (offer.get("model_id").and_then(Value::as_str), price("prompt"), price("completion")) else { continue };
        if !everyday {
            continue;
        }
        let cost = 1000.0 * (sent * TYPICAL_WORDS_IN + said * TYPICAL_WORDS_OUT);
        list.entry(model.to_string()).and_modify(|least| *least = least.min(cost)).or_insert(cost);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_model_costs_what_its_cheapest_everyday_offer_costs() {
        let offer = |model: &str, sent: &str, said: &str, tier: Value| json!({ "model_id": model, "service_tier": tier, "pricing": { "prompt": sent, "completion": said } });
        let list = read(&json!({ "data": [
            offer("maker/one", "0.000002", "0.000008", Value::Null),
            offer("maker/one", "0.000001", "0.000004", Value::Null),
            offer("maker/one", "0.0000001", "0.0000004", json!("flex")),
            offer("maker/odd", "free", "0", Value::Null),
        ] }));
        assert_eq!(list.len(), 1);
        assert!((list["maker/one"] - 1.9).abs() < 1e-9, "{list:?}");
        assert!(read(&json!({ "error": "x" })).is_empty());
    }

    #[test]
    fn the_list_is_asked_for_once_in_a_while() {
        let prices = Prices::default();
        assert!(prices.take_the_turn());
        assert!(!prices.take_the_turn());
    }
}
