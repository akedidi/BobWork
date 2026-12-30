//! Agent sources compiled into a release. The release workflow injects
//! `BOB_WORK_AGENT_SUPPORT`; local and legacy builds default to every source.

const ALL: [&str; 4] = ["bob", "ica", "ollama", "custom"];

fn configured_value() -> &'static str {
    option_env!("BOB_WORK_AGENT_SUPPORT").unwrap_or("all")
}

pub fn sources() -> Vec<&'static str> {
    parse(configured_value())
}

pub fn supports(source: &str) -> bool {
    sources().contains(&source)
}

fn parse(raw: &str) -> Vec<&'static str> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized == "all" {
        return ALL.to_vec();
    }
    let requested = normalized
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    let enabled = ALL
        .into_iter()
        .filter(|source| requested.contains(source))
        .collect::<Vec<_>>();
    if enabled.is_empty() {
        ALL.to_vec()
    } else {
        enabled
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn parses_all_and_explicit_sources_in_stable_order() {
        assert_eq!(parse("all"), vec!["bob", "ica", "ollama", "custom"]);
        assert_eq!(parse("custom,bob"), vec!["bob", "custom"]);
        assert_eq!(parse("ollama"), vec!["ollama"]);
    }
}
