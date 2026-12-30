//! ContextBuilder v1 (Phase C).
//!
//! Bob Work owns context construction. Budgets allocate Hot / Warm / AgentState
//! tokens; the historical ~85 % auto-condense threshold becomes a **safety net**
//! that only fires when a budgeted composition still exceeds `max_context_ratio`.

use crate::services::bob_context::estimate_tokens;

/// Default Hot Context budget (recent messages / short tool observations).
pub const DEFAULT_HOT_BUDGET_TOKENS: u64 = 6_000;
/// Default Warm Memory budget (conversation summary / structured memory).
pub const DEFAULT_MEMORY_BUDGET_TOKENS: u64 = 3_000;
/// Default AgentState projection budget (goal, constraints, next step).
pub const DEFAULT_AGENT_STATE_BUDGET_TOKENS: u64 = 1_500;
/// Tokens reserved for model completion + upcoming tool turns.
pub const DEFAULT_RESERVE_COMPLETION_TOKENS: u64 = 4_096;
/// Soft cap on hot transcript turns (still truncated by token budget).
pub const DEFAULT_MAX_HOT_MESSAGES: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct ContextBudgets {
    /// Safety-net ratio (legacy auto_condense_threshold, default 0.85).
    pub max_context_ratio: f64,
    pub hot_budget_tokens: u64,
    pub memory_budget_tokens: u64,
    pub agent_state_budget_tokens: u64,
    pub reserve_for_completion: u64,
    pub max_hot_messages: usize,
}

impl Default for ContextBudgets {
    fn default() -> Self {
        Self {
            max_context_ratio: 0.85,
            hot_budget_tokens: DEFAULT_HOT_BUDGET_TOKENS,
            memory_budget_tokens: DEFAULT_MEMORY_BUDGET_TOKENS,
            agent_state_budget_tokens: DEFAULT_AGENT_STATE_BUDGET_TOKENS,
            reserve_for_completion: DEFAULT_RESERVE_COMPLETION_TOKENS,
            max_hot_messages: DEFAULT_MAX_HOT_MESSAGES,
        }
    }
}

impl ContextBudgets {
    pub fn from_settings(
        max_context_ratio: f64,
        hot_budget_tokens: Option<u64>,
        memory_budget_tokens: Option<u64>,
        agent_state_budget_tokens: Option<u64>,
        reserve_for_completion: Option<u64>,
    ) -> Self {
        let mut budgets = Self::default();
        if max_context_ratio.is_finite() && max_context_ratio > 0.0 && max_context_ratio < 1.0 {
            budgets.max_context_ratio = max_context_ratio;
        }
        if let Some(value) = hot_budget_tokens.filter(|v| *v > 0) {
            budgets.hot_budget_tokens = value;
        }
        if let Some(value) = memory_budget_tokens.filter(|v| *v > 0) {
            budgets.memory_budget_tokens = value;
        }
        if let Some(value) = agent_state_budget_tokens.filter(|v| *v > 0) {
            budgets.agent_state_budget_tokens = value;
        }
        if let Some(value) = reserve_for_completion.filter(|v| *v > 0) {
            budgets.reserve_for_completion = value;
        }
        budgets
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotMessage {
    pub author: String,
    pub content: String,
}

#[derive(Debug, Clone, Default)]
pub struct ContextBuildInput {
    pub context_window: u64,
    pub budgets: ContextBudgets,
    /// Compact AgentState projection (goal / constraints / next step). Never CoT.
    pub agent_state_block: Option<String>,
    /// Warm memory (conversation summary).
    pub warm_summary: Option<String>,
    /// Recent transcript turns (cold history must not be dumped wholesale).
    pub hot_messages: Vec<HotMessage>,
    /// Already-assembled instructions + current user request (no history).
    pub instructions_and_request: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContextComposition {
    pub context_window: u64,
    pub agent_state_tokens: u64,
    pub warm_memory_tokens: u64,
    pub hot_tokens: u64,
    pub prompt_tokens: u64,
    pub reserved_completion: u64,
    pub total_estimated: u64,
    pub utilization: f64,
    pub hot_messages_included: usize,
    pub hot_messages_available: usize,
    pub summary_truncated: bool,
    pub agent_state_truncated: bool,
}

#[derive(Debug, Clone)]
pub struct BuiltContext {
    pub user_prompt: String,
    pub composition: ContextComposition,
    /// True when budgeted composition still exceeds the safety-net ratio.
    pub needs_safety_net_compaction: bool,
}

pub struct ContextBuilder;

impl ContextBuilder {
    pub fn build(input: ContextBuildInput) -> BuiltContext {
        let window = input.context_window.max(1);
        let budgets = input.budgets;

        let (agent_state_text, agent_state_truncated) = clip_to_budget(
            input.agent_state_block.as_deref().unwrap_or(""),
            budgets.agent_state_budget_tokens,
        );
        let (summary_text, summary_truncated) = clip_to_budget(
            input.warm_summary.as_deref().unwrap_or(""),
            budgets.memory_budget_tokens,
        );

        let available_hot = input.hot_messages.len();
        let hot_candidates: Vec<&HotMessage> = {
            let start = available_hot.saturating_sub(budgets.max_hot_messages);
            input.hot_messages[start..].iter().collect()
        };
        let (hot_block, hot_included) =
            select_hot_messages(&hot_candidates, budgets.hot_budget_tokens);

        let mut sections = Vec::new();
        if !agent_state_text.trim().is_empty() {
            sections.push(format!(
                "AgentState (compact):\n{}",
                agent_state_text.trim()
            ));
        }
        if !summary_text.trim().is_empty() {
            sections.push(format!(
                "Warm memory / conversation summary:\n{}",
                summary_text.trim()
            ));
        }
        if !hot_block.trim().is_empty() {
            sections.push(format!("Hot context (recent turns):\n{}", hot_block.trim()));
        }
        sections.push(input.instructions_and_request.trim().to_string());
        let user_prompt = sections
            .into_iter()
            .filter(|section| !section.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");

        let agent_state_tokens = estimate_tokens(&agent_state_text);
        let warm_memory_tokens = estimate_tokens(&summary_text);
        let hot_tokens = estimate_tokens(&hot_block);
        let prompt_tokens = estimate_tokens(input.instructions_and_request.trim());
        let reserved = budgets.reserve_for_completion;
        let total_estimated = agent_state_tokens
            .saturating_add(warm_memory_tokens)
            .saturating_add(hot_tokens)
            .saturating_add(prompt_tokens)
            .saturating_add(reserved);
        let utilization = total_estimated as f64 / window as f64;
        let needs_safety_net_compaction = utilization >= budgets.max_context_ratio;

        BuiltContext {
            user_prompt,
            composition: ContextComposition {
                context_window: window,
                agent_state_tokens,
                warm_memory_tokens,
                hot_tokens,
                prompt_tokens,
                reserved_completion: reserved,
                total_estimated,
                utilization,
                hot_messages_included: hot_included,
                hot_messages_available: available_hot,
                summary_truncated,
                agent_state_truncated,
            },
            needs_safety_net_compaction,
        }
    }
}

/// Safety-net gate used by Bob / ICA call sites.
pub fn safety_net_should_compact(
    enabled: bool,
    built: &BuiltContext,
    is_condensing: bool,
    seconds_since_last: Option<f64>,
    cooldown_secs: f64,
) -> bool {
    if !enabled || is_condensing || !built.needs_safety_net_compaction {
        return false;
    }
    if let Some(elapsed) = seconds_since_last {
        if elapsed < cooldown_secs {
            return false;
        }
    }
    true
}

fn clip_to_budget(text: &str, budget_tokens: u64) -> (String, bool) {
    let trimmed = text.trim();
    if trimmed.is_empty() || budget_tokens == 0 {
        return (String::new(), false);
    }
    let estimated = estimate_tokens(trimmed);
    if estimated <= budget_tokens {
        return (trimmed.to_string(), false);
    }
    // chars/4 estimate → keep ~budget*4 chars, leave room for ellipsis.
    let max_chars = (budget_tokens.saturating_mul(4).saturating_sub(20)) as usize;
    let clipped: String = trimmed.chars().take(max_chars.max(32)).collect();
    (format!("{clipped}…"), true)
}

fn select_hot_messages(messages: &[&HotMessage], budget_tokens: u64) -> (String, usize) {
    if messages.is_empty() || budget_tokens == 0 {
        return (String::new(), 0);
    }
    let mut selected: Vec<String> = Vec::new();
    let mut used = 0u64;
    // Prefer newest turns: walk reverse, then reverse for display.
    for message in messages.iter().rev() {
        let role = if message.author.eq_ignore_ascii_case("user") {
            "User"
        } else if message.author.eq_ignore_ascii_case("assistant") {
            "Assistant"
        } else {
            message.author.as_str()
        };
        let body: String = message.content.chars().take(400).collect();
        let line = format!("[{role}]: {body}");
        let cost = estimate_tokens(&line);
        if used.saturating_add(cost) > budget_tokens {
            if selected.is_empty() {
                // Always keep at least one newest turn, clipped.
                let (clipped, _) = clip_to_budget(&line, budget_tokens);
                if !clipped.is_empty() {
                    selected.push(clipped);
                }
            }
            break;
        }
        used = used.saturating_add(cost);
        selected.push(line);
    }
    selected.reverse();
    let count = selected.len();
    (selected.join("\n"), count)
}

/// Compact AgentState projection for ContextBuilder (no private CoT).
pub fn agent_state_projection(
    objective: &str,
    status: &str,
    current_step: Option<&str>,
    constraints: &[String],
    unresolved: &[String],
) -> String {
    let mut lines = vec![
        format!("objective: {}", objective.trim()),
        format!("status: {}", status.trim()),
    ];
    if let Some(step) = current_step
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        lines.push(format!("current_step: {step}"));
    }
    if !constraints.is_empty() {
        lines.push(format!("constraints: {}", constraints.join("; ")));
    }
    if !unresolved.is_empty() {
        lines.push(format!("unresolved: {}", unresolved.join("; ")));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_prefer_hot_and_summary_over_dumping_all_history() {
        let hot = (0..20)
            .map(|i| HotMessage {
                author: if i % 2 == 0 { "user" } else { "assistant" }.into(),
                content: format!("message {i} {}", "x".repeat(200)),
            })
            .collect::<Vec<_>>();
        let built = ContextBuilder::build(ContextBuildInput {
            context_window: 32_000,
            budgets: ContextBudgets {
                hot_budget_tokens: 800,
                memory_budget_tokens: 200,
                agent_state_budget_tokens: 100,
                reserve_for_completion: 1_000,
                max_hot_messages: 8,
                max_context_ratio: 0.85,
            },
            agent_state_block: Some("objective: fix tests\nstatus: running".into()),
            warm_summary: Some("Previous work kept goals and TODOs.".into()),
            hot_messages: hot,
            instructions_and_request: "Please continue.".into(),
        });
        assert!(built.composition.hot_messages_included <= 8);
        assert!(built.composition.hot_messages_included < built.composition.hot_messages_available);
        assert!(built.user_prompt.contains("Warm memory"));
        assert!(built.user_prompt.contains("Hot context"));
        assert!(built.user_prompt.contains("Please continue."));
        assert!(built.composition.hot_tokens <= 800);
    }

    #[test]
    fn safety_net_only_when_budgeted_composition_still_high() {
        let small = ContextBuilder::build(ContextBuildInput {
            context_window: 128_000,
            budgets: ContextBudgets::default(),
            agent_state_block: None,
            warm_summary: None,
            hot_messages: vec![],
            instructions_and_request: "hello".into(),
        });
        assert!(!small.needs_safety_net_compaction);
        assert!(!safety_net_should_compact(true, &small, false, None, 45.0));

        let huge_request = "word ".repeat(40_000);
        let large = ContextBuilder::build(ContextBuildInput {
            context_window: 8_000,
            budgets: ContextBudgets {
                max_context_ratio: 0.85,
                reserve_for_completion: 100,
                ..ContextBudgets::default()
            },
            agent_state_block: None,
            warm_summary: None,
            hot_messages: vec![],
            instructions_and_request: huge_request,
        });
        assert!(large.needs_safety_net_compaction);
        assert!(safety_net_should_compact(true, &large, false, None, 45.0));
        assert!(!safety_net_should_compact(
            true,
            &large,
            false,
            Some(10.0),
            45.0
        ));
        assert!(!safety_net_should_compact(false, &large, false, None, 45.0));
    }

    #[test]
    fn agent_state_projection_stays_compact() {
        let text = agent_state_projection(
            "Ship Phase C",
            "running",
            Some("wire ICA"),
            &["no Agno memory".into()],
            &["verify tests".into()],
        );
        assert!(text.contains("objective: Ship Phase C"));
        assert!(text.contains("current_step: wire ICA"));
        assert!(text.contains("constraints: no Agno memory"));
    }
}
