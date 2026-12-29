//! What a service says about an account, saved by a script just as it came.
use super::{num, Money, Plan};
use serde_json::Value;

/// Nothing if it is none of those that are known.
pub(super) fn plans(v: &Value, from: &str, seen: i64) -> Vec<Plan> {
    let account = |maker: &str, balance: Option<Money>| {
        let balance = balance?;
        Some(Plan { id: format!("{from}#{maker} {}", balance.unit), name: maker.into(), maker: maker.into(), balance: Some(balance), seen, ..Default::default() })
    };
    // Deepseek has a purse for each currency. What was given for free is part of the total.
    if let Some(purses) = v.get("balance_infos").and_then(Value::as_array) {
        let purse = |b: &Value| account("DeepSeek", Money::new(num(b, &["total_balance"])?, b.get("currency")?.as_str()?));
        return purses.iter().filter_map(purse).collect();
    }
    let router = |d: &Value| account("OpenRouter", Money::new(num(d, &["total_credits"])? - num(d, &["total_usage"])?, "USD"));
    v.get("data").and_then(router).into_iter().collect()
}
