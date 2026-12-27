//! The quickest model of an account for a small question, found in what the
//! maker says of each: its words and its price class (ADR-0110). No model is
//! named here, so a new one counts as soon as the account offers it.

use serde_json::Value;

/// What makers write of a model that is meant for small, quick work.
const QUICK: &[(&str, i32)] = &[
    ("fastest", 4),
    ("lightweight", 4),
    ("cheapest", 4),
    ("low cost", 3),
    ("low-cost", 3),
    ("affordable", 3),
    ("quick", 2),
    ("fast", 2),
    ("cheap", 2),
    ("small", 2),
    ("simple", 1),
    ("efficient", 1),
];
/// And of one for the opposite.
const HEAVY: &[(&str, i32)] = &[
    ("very high cost", 5),
    ("high cost", 4),
    ("toughest", 4),
    ("most capable", 4),
    ("most powerful", 4),
    ("powerful", 3),
    ("frontier", 3),
    ("complex", 3),
    ("deep", 2),
    ("medium cost", 1),
];

fn score(m: &Value) -> i32 {
    let says = format!(
        "{} {}",
        m["name"].as_str().unwrap_or_default(),
        m["description"].as_str().unwrap_or_default()
    )
    .to_lowercase();
    // The strongest word counts, so that a long text is worth no more than a short one.
    let most = |list: &[(&str, i32)]| {
        list.iter()
            .filter(|(w, _)| says.contains(w))
            .map(|(_, n)| *n)
            .max()
            .unwrap_or(0)
    };
    let price = m["_meta"]
        .as_object()
        .into_iter()
        .flatten()
        .find(|(k, _)| k.to_lowercase().ends_with("pricecategory"))
        .and_then(|(_, v)| v.as_str())
        .map_or(0, |p| match p {
            "low" => 2,
            "high" => -4,
            "very_high" => -6,
            _ => 0,
        });
    most(QUICK) - most(HEAVY) + price
}

/// The value and name of the quickest one; `None` where the maker says of none
/// that it is quick. Of equal ones the first counts: makers list the newest first.
#[must_use]
pub(crate) fn quickest(options: &[Value]) -> Option<(String, String)> {
    let models = options.iter().find(|o| o["category"] == "model")?;
    let mut best: Option<(i32, &Value)> = None;
    for m in models["options"].as_array()?.iter().flat_map(|o| {
        o["options"]
            .as_array()
            .map_or_else(|| vec![o], |g| g.iter().collect())
    }) {
        let off = m["_meta"].as_object().is_some_and(|x| {
            x.iter().any(|(k, v)| {
                k.to_lowercase().ends_with("enablement")
                    && v.as_str().is_some_and(|v| v != "enabled")
            })
        });
        let n = score(m);
        if !off && n > 1 && best.is_none_or(|(b, _)| n > b) {
            best = Some((n, m));
        }
    }
    let (_, m) = best?;
    let value = m["value"].as_str()?.to_owned();
    let name = m["name"].as_str().unwrap_or(&value).to_owned();
    Some((value, name))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    fn of(models: &Value) -> Option<String> {
        quickest(&[
            json!({"category":"mode"}),
            json!({"category":"model","options":models}),
        ])
        .map(|m| m.0)
    }

    #[test]
    fn the_makers_words_tell_which_is_quick() {
        let said = json!([
            {"value":"default","name":"Default (recommended)","description":"Grand 9"},
            {"value":"g","name":"Grand 9","description":"For complex work and everyday tasks"},
            {"value":"m","name":"Middle 9","description":"Most efficient for simpler tasks"},
            {"value":"new","name":"Tiny 9","description":"Fastest for quick answers"},
            {"value":"old","name":"Tiny 8","description":"Fastest for quick answers"},
        ]);
        assert_eq!(of(&said).unwrap(), "new");
        // By price, in groups; one that is switched off does not count.
        let priced = json!([{"name":"All","options":[
            {"value":"auto","name":"Auto","description":"Picks the best model"},
            {"value":"off","name":"A","description":"Lightweight · Low cost","_meta":{"xEnablement":"disabled"}},
            {"value":"v","name":"B","description":"Versatile · Low cost","_meta":{"xPriceCategory":"low"}},
            {"value":"l","name":"C","description":"Lightweight · Low cost","_meta":{"xPriceCategory":"low"}},
            {"value":"h","name":"D","description":"Powerful, fast · High cost","_meta":{"xPriceCategory":"high"}},
        ]}]);
        assert_eq!(of(&priced).unwrap(), "l");
        // Nothing said: nothing guessed.
        assert_eq!(
            of(&json!([{"value":"a","name":"A"},{"value":"b","name":"B"}])),
            None
        );
        assert_eq!(quickest(&[]), None);
    }
}
