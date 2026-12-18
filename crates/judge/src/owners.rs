use crate::Result;

pub struct Owners(Vec<String>);

impl Owners {
    pub fn parse(text: &str) -> Result<Self> {
        let mut rules = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let mut fields = line.split_whitespace();
            let Some(pattern) = fields.next() else {
                continue;
            };
            let name = pattern
                .strip_prefix("**/")
                .or_else(|| pattern.strip_prefix('/'));
            let valid = name.is_some_and(|s| {
                !s.contains(['*', '?', '[', ']', '\\', '!', '#'])
                    && (!pattern.starts_with("**/") || !s.trim_end_matches('/').contains('/'))
                    && s.strip_suffix('/')
                        .unwrap_or(s)
                        .split('/')
                        .all(|part| !matches!(part, "" | "." | ".."))
            });
            let owners: Vec<_> = fields.collect();
            if !valid
                || owners.is_empty()
                || owners
                    .iter()
                    .any(|s| !s.starts_with('@') || s.len() < 2 || s.contains('#'))
            {
                return Err(format!("unsupported CODEOWNERS line {}", i + 1).into());
            }
            rules.push(pattern.to_lowercase());
        }
        Ok(Self(rules))
    }

    #[must_use]
    pub fn protects(&self, path: &str) -> bool {
        let lower = path.to_lowercase();
        let path = lower.trim_matches('/');
        self.0.iter().any(|rule| {
            if let Some(name) = rule.strip_prefix("**/") {
                path.split('/')
                    .any(|part| part == name.trim_end_matches('/'))
            } else {
                path.strip_prefix(rule.trim_matches('/'))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            }
        })
    }
}
