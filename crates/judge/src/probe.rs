use std::collections::BTreeSet;

use serde_json::Value;

pub fn plant(_source: &str, _mutants: &[(usize, &Value)]) -> Result<String, String> {
    Err("not built yet".to_owned())
}

#[must_use]
pub fn named(_output: &str) -> BTreeSet<usize> {
    BTreeSet::new()
}
