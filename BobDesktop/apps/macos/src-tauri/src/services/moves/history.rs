//! Bounded retrieval of ideas actually mentioned in authorized conversations.
//! History is evidence, never fresh authorization to implement an old idea.
use super::{models::*, store::bounded};
use crate::{db::Database, error::AppResult};
use chrono::{DateTime, Utc};
use rusqlite::params;
use serde_json::json;
use std::collections::HashMap;

fn compact(text: &str, limit: usize) -> String {
    bounded(
        &text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>(),
        limit,
    )
}

pub(super) fn collect(
    db: &Database,
    settings: &MovesSettings,
    now: DateTime<Utc>,
) -> AppResult<Vec<MoveSource>> {
    if !settings.include_conversations || !settings.project_ideas_enabled {
        return Ok(vec![]);
    }
    let c = db.connection();
    // Page every six hours, not on every scan, so older conversations eventually
    // get a turn without forcing an unbounded transcript into the model.
    let filter = r#"FROM messages m JOIN conversations c ON c.id=m.conversation_id
      WHERE c.archived=0 AND m.author IN ('user','assistant') AND m.send_state='sent'
      AND (c.project_id IS NULL OR EXISTS(SELECT 1 FROM projects p WHERE p.id=c.project_id AND p.archived=0))
      AND (?1='[]' OR c.project_id IN (SELECT value FROM json_each(?1)))
      AND NOT EXISTS(SELECT 1 FROM moves w WHERE w.conversation_id=c.id)
      AND NOT EXISTS(SELECT 1 FROM moves_agents a WHERE a.conversation_id=c.id AND a.paused=1)
      AND (m.author='user' OR NOT EXISTS(SELECT 1 FROM moves_agents a WHERE a.conversation_id=c.id))
      AND (lower(m.content) LIKE '%idée%' OR lower(m.content) LIKE '%idea%' OR lower(m.content) LIKE '%on pourrait%'
        OR lower(m.content) LIKE '%plus tard%' OR lower(m.content) LIKE '%piste%' OR lower(m.content) LIKE '%à explorer%'
        OR lower(m.content) LIKE '%à creuser%' OR lower(m.content) LIKE '%faudrait%' OR lower(m.content) LIKE '%j’aimerais%'
        OR lower(m.content) LIKE '%what if%' OR lower(m.content) LIKE '%we could%' OR lower(m.content) LIKE '%suggest%')
      AND NOT EXISTS(SELECT 1 FROM moves w,json_each(w.payload,'$.sources') s WHERE json_extract(s.value,'$.id')='history:'||m.id)"#;
    let scope = serde_json::to_string(&settings.project_ids)?;
    let total: u32 = c.query_row(&format!("SELECT count(*) {filter}"), [&scope], |r| r.get(0))?;
    let pages = total.div_ceil(120).max(1);
    let page = (now.timestamp().div_euclid(21600) as u64 % pages as u64) as u32;
    let mut q=c.prepare(&format!("SELECT m.id,m.author,m.content,m.created_at,c.id,c.title,c.project_id,coalesce(c.summary,'') {filter} ORDER BY CASE WHEN m.author='user' THEN 0 ELSE 1 END,m.created_at DESC LIMIT 120 OFFSET ?2"))?;
    let rows = q
        .query_map(params![scope, page * 120], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, String>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut per_chat = HashMap::<String, u32>::new();
    let mut sources = Vec::new();
    for (id, speaker, content, occurred, cid, title, pid, summary) in rows {
        if sources.len() >= 8 {
            break;
        }
        let count = per_chat.entry(cid.clone()).or_default();
        if *count >= 2 {
            continue;
        }
        if super::humanize::is_ephemeral_test_work(&title, &content) {
            continue;
        }
        let excerpt = compact(&content, 260);
        // Prefer silence over truncated mid-sentence RAG debris in discovery.
        if !super::humanize::usable_idea_excerpt(&excerpt)
            && !super::humanize::usable_idea_excerpt(&compact(&content, 180))
        {
            continue;
        }
        let candidate_excerpt = if super::humanize::usable_idea_excerpt(&excerpt) {
            excerpt.clone()
        } else {
            compact(&content, 180)
        };
        if super::humanize::is_low_quality_history_idea(&title, &candidate_excerpt) {
            continue;
        }
        *count += 1;
        let mut latest=c.prepare("SELECT author,content FROM messages WHERE conversation_id=?1 AND author IN ('user','assistant') AND send_state='sent' ORDER BY created_at DESC LIMIT 2")?;
        let recent = latest
            .query_map([&cid], |r| {
                Ok(format!(
                    "{}: {}",
                    r.get::<_, String>(0)?,
                    compact(&r.get::<_, String>(1)?, 70)
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
            .join(" | ");
        let usable_excerpt = candidate_excerpt;
        let detail=json!({"speaker":speaker,"excerpt":usable_excerpt,"occurredAt":occurred,"latestContext":compact(&recent,160),"conversationSummary":compact(&summary,60),"status":"Past idea; current relevance and completion must be checked, not assumed."}).to_string();
        if detail.chars().count() > 1200 {
            continue;
        }
        sources.push(MoveSource {
            id: format!("history:{id}"),
            kind: "conversation_idea".into(),
            title: bounded(&super::humanize::human_work_title(&title), 150),
            detail,
            project_id: pid,
            conversation_id: Some(cid),
        });
    }
    Ok(sources)
}

pub(super) fn supports_quote(source: &MoveSource, quote: &str) -> bool {
    source.kind == "conversation_idea"
        && (12..=260).contains(&quote.chars().count())
        && serde_json::from_str::<serde_json::Value>(&source.detail)
            .ok()
            .and_then(|v| {
                v.get("excerpt")
                    .and_then(|x| x.as_str())
                    .map(|x| x.contains(quote))
            })
            .unwrap_or(false)
}
