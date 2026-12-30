//! User-facing copy for Bot tips: short, human, no E2E/tool/engine dumps.
//! Hard exclusion: ephemeral tests, connector smoke, map/geocode harnesses,
//! and low-quality history fragments must never become Bot tips.
use super::store::bounded;
use regex::Regex;
use std::sync::OnceLock;

fn e2e_marker() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b[A-Z0-9]+(?:[-_]E2E|E2E)[-_][A-Z0-9_-]+\b|\bE2E[-_][A-Z0-9_-]+\b")
            .expect("e2e marker regex")
    })
}

fn tool_jargon() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:mcp__)?bob-work-[a-z0-9_-]+\b|\bmap_(?:route|geocode|search_poi|reverse_geocode|current_location)\b|\buse_mcp_tool\b|\bmcp__[a-z0-9_-]+\b",
        )
        .expect("tool jargon regex")
    })
}

fn meta_title_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(Une\s+piste\s+évoquée\s+à\s+reprendre|Piste\s+à\s+reprendre|Débloquer|Décision|Mise\s+à\s+jour|Projet|Connecteur|Intégration)\s*[—\-–:]\s*",
        )
        .expect("meta title prefix regex")
    })
}

fn smoke_constraint() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:une\s+phrase|pas\s+de\s+sous[- ]?agent|réponds\s+juste|confirme\s+le\s+(?:format|nom)|lat\s*/\s*lon|lat/lon)",
        )
        .expect("smoke constraint regex")
    })
}

/// Ephemeral live/E2E harness, connector smoke, and map/geocode validation work
/// must not become a user-facing Bot tip, digest point, or history idea.
pub(super) fn is_ephemeral_test_work(title: &str, detail: &str) -> bool {
    let blob = format!("{title}\n{detail}");
    let upper = blob.to_ascii_uppercase();
    let lower = blob.to_ascii_lowercase();

    if lower.starts_with("validation locale") || lower.starts_with("validation recherche offres") {return true}
    if e2e_marker().is_match(&blob) {
        return true;
    }
    if upper.split_whitespace().any(|t| t.starts_with("DOT_")) {
        return true;
    }
    if upper.contains("LIVE-TEST")
        || upper.contains("LIVE_TEST")
        || upper.contains("DOT_LIVE")
        || upper.contains("MAPROUTE-E2E")
        || upper.contains("MAPROUTE")
    {
        return true;
    }

    // Telegram connector / remote-control smoke objectives.
    if lower.contains("telegram")
        && (lower.contains("ok telegram")
            || lower.contains("réponds juste")
            || lower.contains("live-test")
            || lower.contains("live_test")
            || lower.contains("retest")
            || lower.contains("confirme le format")
            || lower.contains("confirme le nom")
            || lower.contains("upload")
            || lower.contains("photo")
            || lower.contains("fichier")
            || smoke_constraint().is_match(&blob))
    {
        return true;
    }
    if lower.contains("ok telegram") || lower.contains("réponds juste : ok") {
        return true;
    }

    // Map / geocode / MCP tool-smoke from validation campaigns.
    if tool_jargon().is_match(&blob) || lower.contains("utilise bob-work") {
        return true;
    }
    let geoish = lower.contains("géocode")
        || lower.contains("geocode")
        || lower.contains("map_route")
        || lower.contains("itinéraire")
        || lower.contains("itineraire");
    if geoish
        && (smoke_constraint().is_match(&blob)
            || lower.contains("tour eiffel")
            || lower.contains("louvre")
            || lower.contains("bob-work-map"))
    {
        return true;
    }
    if smoke_constraint().is_match(&blob)
        && (lower.contains("tour eiffel")
            || lower.contains("louvre")
            || lower.contains("outil mcp")
            || lower.contains("mcp"))
    {
        return true;
    }

    false
}

/// Cheap « configure MCP / Integrations / connecteur » nagware — prefer silence.
/// Dot must propose concrete work from history/projects/approvals, never setup lectures.
/// Do not match mere status evidence (« Config status: configured ») — only user-facing setup asks.
pub(super) fn is_connector_setup_nag(title: &str, detail: &str) -> bool {
    let blob = format!("{title}\n{detail}").to_ascii_lowercase();
    let connectorish = blob.contains("mcp")
        || blob.contains("connecteur")
        || blob.contains("connector")
        || blob.contains("intégration")
        || blob.contains("integration")
        || blob.contains("oauth")
        || title.to_ascii_lowercase().starts_with("connecteur")
        || title.to_ascii_lowercase().starts_with("intégration")
        || title.to_ascii_lowercase().starts_with("integration");
    if !connectorish {
        return false;
    }
    blob.contains("configures un")
        || blob.contains("configurer")
        || blob.contains("dans intégrations")
        || blob.contains("dans integrations")
        || blob.contains("si tu en configures")
        || blob.contains("pas encore de connecteur")
        || blob.contains("sous la main")
        || blob.contains("veille locale")
        || blob.contains("aucun connecteur")
        || blob.contains("no mcp servers")
        || blob.contains("not_configured")
        || blob.contains("available_not_connected")
        || blob.contains("te guide pour")
        || blob.contains("guide pour la brancher")
        || blob.contains("lequel brancher")
        || blob.contains("réactiver le connecteur")
        || blob.contains("reactiver le connecteur")
        || (blob.contains("désactiv") && (blob.contains("veux-tu") || blob.contains("activer")))
        || (blob.contains("desactiv") && (blob.contains("veux-tu") || blob.contains("activer")))
        || (blob.contains("configuré mais") && blob.contains("désactiv"))
        || (blob.contains("configure mais") && blob.contains("desactiv"))
        || (blob.contains("pas encore")
            && (blob.contains("connect") || blob.contains("brancher") || blob.contains("configur")))
}

/// Tips about building Dot/Bot/Moves itself, product demos, or UX jargon —
/// ChatGPT Dot never proposes « improve my ambient suggestions ». Prefer silence.
pub(super) fn is_product_meta_work(title: &str, detail: &str) -> bool {
    let blob = format!("{title}\n{detail}").to_ascii_lowercase();
    let meta_vocab = [
        "suggestions ambiantes",
        "suggestion ambiante",
        "ambient suggestion",
        "maze de veilles",
        "labyrinthe de veille",
        "per-watch",
        "démo dot",
        "demo dot",
        "dots-parity",
        "bot-proactive",
        "proactivité de bot",
        "proactivite de bot",
        "moves.md",
        "bot hub",
        "espace bot",
        "veilles disponibles",
        "jobwatchenabled",
        "includeconversations",
        "projectideasenabled",
        "tip budget",
        "tip_daily",
        "moves_telemetry",
        "signal.txt",
        "watch-noproj",
    ];
    if meta_vocab.iter().any(|m| blob.contains(m)) {
        return true;
    }
    // « Bob level N » / scaffolding about Dot itself (not the user's career).
    if blob.contains("bob level") || blob.contains("bob-level") {
        return true;
    }
    if blob.contains("bob work")
        && (blob.contains("démo")
            || blob.contains("demo")
            || blob.contains("proactiv")
            || blob.contains("suggestions ambiantes")
            || blob.contains("maze de veille"))
    {
        return true;
    }
    // Self-referential Bot/Dot product work (not the user's real life).
    let about_self = blob.contains("chatgpt dot")
        || blob.contains("agent proactif")
        || ((blob.contains(" démo dot")
            || blob.contains("demo dot")
            || blob.contains("démo de dot")
            || blob.contains("demo de bot")
            || blob.contains("démo de bot"))
            || (blob.contains("dot")
                && (blob.contains("suggestions ambiantes")
                    || blob.contains("maze de veille")
                    || blob.contains("proactivité"))));
    if about_self {
        return true;
    }
    false
}

/// Lab / course / truncated history subjects — prefer silence over Bot tips.
pub(super) fn is_low_quality_history_idea(title: &str, excerpt: &str) -> bool {
    let blob = format!("{title}\n{excerpt}");
    let lower = blob.to_ascii_lowercase();
    if is_ephemeral_test_work(title, excerpt) {
        return true;
    }
    if is_product_meta_work(title, excerpt) {
        return true;
    }
    if !usable_idea_excerpt(excerpt) && !excerpt.trim().is_empty() {
        return true;
    }
    let labish = lower.contains("compléter le cours")
        || lower.contains("completer le cours")
        || lower.contains("selon document")
        || lower.contains("modules du lab")
        || lower.contains("checklist demande")
        || lower.contains("étape que vous présentez")
        || (lower.contains("cours") && lower.contains("document") && lower.contains("checklist"))
        || (lower.contains("lab") && (lower.contains("module") || lower.contains("checklist")));
    if labish {
        return true;
    }
    // Title alone is a course-lab fragment with no clear personal intent.
    let title_l = title.to_ascii_lowercase();
    if title_l.contains("compléter le cours") || title_l.contains("selon document") {
        return true;
    }
    false
}

/// Strip E2E markers, MCP/tool ids, and redundant meta labels from a title.
pub(super) fn human_work_title(title: &str) -> String {
    let mut text = title.trim().to_string();
    for _ in 0..4 {
        let next = meta_title_prefix().replace(&text, "").to_string();
        if next == text {
            break;
        }
        text = next;
    }
    text = e2e_marker().replace_all(&text, " ").to_string();
    text = tool_jargon().replace_all(&text, " ").to_string();
    // Drop “Utilise … :” / “Use … :” tool-instruction wrappers.
    if let Some(idx) = text.find(':') {
        let (head, tail) = text.split_at(idx);
        let head_l = head.to_ascii_lowercase();
        if head_l.contains("utilise")
            || head_l.contains("utiliser")
            || head_l.trim() == "use"
            || head_l.contains("use ")
        {
            text = tail.trim_start_matches(':').trim().to_string();
        }
    }
    let cleaned = text
        .split_whitespace()
        .filter(|token| {
            let upper = token.to_ascii_uppercase();
            !upper.starts_with("DOT_")
                && !token.contains("/Users/")
                && !token.contains("/tmp/")
                && !token.eq_ignore_ascii_case("mcp")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = cleaned
        .trim_matches(|c: char| c == '-' || c == '—' || c == '–' || c == ':' || c.is_whitespace())
        .trim()
        .to_string();
    if cleaned.is_empty() {
        "ce travail".into()
    } else {
        bounded(&cleaned, 90)
    }
}

/// Map raw task/engine failure text to a short French reason.
pub(super) fn human_blocker_reason(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("being unloaded")
        || (lower.contains("model") && lower.contains("unload"))
        || lower.contains("model is loading")
        || (lower.contains("modèle") && lower.contains("indispon"))
    {
        return "le modèle local était indisponible un instant".into();
    }
    if lower.contains("request aborted") || lower.contains("aborted") {
        return "la requête a été interrompue — on peut réessayer".into();
    }
    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("délai") {
        return "le délai d’attente a été dépassé".into();
    }
    if lower.contains("429") || lower.contains("rate limit") {
        return "le fournisseur IA a atteint sa limite de requêtes".into();
    }
    if lower.contains("401") || lower.contains("403") || lower.contains("auth") {
        return "l’authentification du modèle a échoué".into();
    }
    if lower.contains("awaiting_info") || lower.contains("manque") {
        // Prefer a short human summary line if present.
        if let Some(line) = detail
            .lines()
            .map(str::trim)
            .find(|line| {
                !line.is_empty()
                    && !line.starts_with("État constaté")
                    && !line.to_ascii_lowercase().contains("bob execution failed")
                    && !line.starts_with('{')
                    && !line.starts_with('[')
            })
        {
            let cleaned = strip_engine_noise(line);
            if !cleaned.is_empty() && cleaned.chars().count() <= 120 {
                return cleaned;
            }
        }
        return "il manque une information pour continuer".into();
    }
    let cleaned = strip_engine_noise(detail);
    if cleaned.is_empty()
        || cleaned.to_ascii_lowercase().contains("bob execution failed")
        || cleaned.contains("[{")
        || cleaned.contains("\"message\"")
    {
        return "ça n’a pas abouti".into();
    }
    bounded(&cleaned, 120)
}

fn strip_engine_noise(raw: &str) -> String {
    let mut text = raw.replace("État constaté : failed.", " ");
    text = text.replace("État constaté : awaiting_info.", " ");
    text = text.replace("État constaté : failed", " ");
    text = text.replace("État constaté : awaiting_info", " ");
    // Drop JSON / stack fragments.
    if let Some(idx) = text.find("[{") {
        text.truncate(idx);
    }
    if let Some(idx) = text.find("{\"") {
        text.truncate(idx);
    }
    let without_model = Regex::new(r"(?i)model\s+'[^']+'")
        .ok()
        .map(|re| re.replace_all(&text, "modèle").to_string())
        .unwrap_or(text);
    without_model
        .split_whitespace()
        .filter(|token| {
            let upper = token.to_ascii_uppercase();
            !upper.starts_with("DOT_")
                && !e2e_marker().is_match(token)
                && !tool_jargon().is_match(token)
        })
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .trim_matches(|c: char| c == '.' || c == ',' || c == ':' || c == '-' || c.is_whitespace())
        .to_string()
}

/// One-glance blocked tip. Returns None when the work is ephemeral test noise.
pub(super) fn blocked_tip_copy(title: &str, detail: &str) -> Option<(String, String, String)> {
    if is_ephemeral_test_work(title, detail) {
        return None;
    }
    let subject = human_work_title(title);
    let reason = human_blocker_reason(detail);
    let tip_title = format!("Débloquer — {subject}");
    let summary = format!(
        "{subject} n’a pas pu aboutir ({reason}). Je peux préparer un diagnostic en lecture seule — tu veux que je m’en occupe ?"
    );
    let action = format!(
        "Propose en français (≤3 lignes, ton Dot) une piste de déblocage en lecture seule pour « {subject} » ({reason}). Ne relance pas l’opération échouée. Une seule question claire."
    );
    Some((tip_title, summary, action))
}

/// Reject mid-sentence RAG debris (truncated at compact limits, hanging articles…).
pub(super) fn usable_idea_excerpt(quote: &str) -> bool {
    let q = quote.trim();
    let chars = q.chars().count();
    if !(12..=240).contains(&chars) {
        // 260 is the history compact limit — almost always a hard cut.
        return false;
    }
    if e2e_marker().is_match(q)
        || q.to_ascii_uppercase()
            .split_whitespace()
            .any(|t| t.starts_with("DOT_"))
    {
        return false;
    }
    let lower = q.to_ascii_lowercase();
    if lower.ends_with(" l’")
        || lower.ends_with(" d’")
        || lower.ends_with(" qu’")
        || lower.ends_with(" n’")
        || lower.ends_with(" c’")
        || lower.ends_with(" s’")
        || lower.ends_with(" j’")
        || lower.ends_with(" m’")
        || lower.ends_with(" t’")
        || q.ends_with('’')
        || q.ends_with('\'')
    {
        return false;
    }
    let last = q.chars().last().unwrap_or(' ');
    if last.is_alphanumeric() {
        // Prefer complete clauses; allow short intact phrases ending on a word
        // only when clearly under the truncation cliff.
        if chars >= 180 {
            return false;
        }
        let last_word = q.split_whitespace().last().unwrap_or("");
        if last_word.chars().count() <= 2 {
            return false;
        }
    }
    // Too little topical signal (pure negation debris).
    let words = q.split_whitespace().count();
    if words < 4 {
        return false;
    }
    true
}

/// A topic name alone is not a useful proactive suggestion.
pub(super) fn is_empty_nudge(text:&str)->bool {
    let text=text.to_lowercase();
    text.contains("une suite possible avait été évoquée")
        || text.contains("une ancienne proposition à confirmer")
        || text.contains("tu veux que je te propose une suite courte")
}

/// Idea tip for discovery fallback. None → prefer silence over cryptic fragments.
pub(super) fn idea_tip_copy(
    title: &str,
    excerpt: Option<&str>,
) -> Option<(String, String, String, Option<String>)> {
    let excerpt_text = excerpt.unwrap_or("");
    if is_ephemeral_test_work(title, excerpt_text)
        || is_low_quality_history_idea(title, excerpt_text)
    {
        return None;
    }
    let subject = human_work_title(title);
    if subject == "ce travail" || subject.chars().count() < 6 {
        return None;
    }
    let quote = excerpt
        .map(str::trim)
        .filter(|q| (12..=260).contains(&q.chars().count()))
        .map(str::to_string);
    let usable = quote.as_deref().is_some_and(usable_idea_excerpt);
    if !usable {
        // Store still needs a grounded quote for idea kind — without a clean
        // excerpt, stay silent rather than dumping truncated RAG.
        return None;
    }
    let tip_title = subject.clone();
    let summary = format!(
        "Dans « {subject} », une suite possible avait été évoquée. Toujours d’actualité ? Je peux l’évaluer avant toute mise en œuvre."
    );
    let action = format!(
        "Présente en français (≤3 lignes, ton Dot) la piste liée à « {subject} » sans coller de citation tronquée, et pose une seule question de confirmation."
    );
    Some((tip_title, summary, action, quote))
}

/// Published Bot body for a historical idea — one paragraph, one ask, no dump.
pub(super) fn idea_publish_body(
    title: &str,
    origin_title: Option<&str>,
    origin_cid: Option<&str>,
    suggestion: &str,
) -> Option<String> {
    if suggestion.trim().is_empty() || is_empty_nudge(suggestion) {return None}
    let subject_raw = origin_title.unwrap_or(title);
    if is_ephemeral_test_work(subject_raw, title)
        || is_low_quality_history_idea(subject_raw, "")
        || is_low_quality_history_idea(title, "")
    {
        return None;
    }
    let subject = human_work_title(subject_raw);
    if subject == "ce travail" || subject.chars().count() < 6 {
        return None;
    }
    if is_ephemeral_test_work(&subject, "") {
        return None;
    }
    let mut body = format!("**{subject}**\n\n{}",sanitize_bot_message(suggestion));
    if let Some(cid) = origin_cid.filter(|c| !c.is_empty()) {
        body.push_str(&format!("\n\n[Voir la conversation](/chat/{cid})"));
    }
    Some(body)
}

/// True when the text already ends with a user-facing question (avoid stacked CTAs).
pub(super) fn already_asks(text: &str) -> bool {
    text.trim()
        .trim_end_matches(|c: char| c == '*' || c == '_' || c == '"' || c == '»' || c.is_whitespace())
        .ends_with('?')
}

/// Strip model scaffolding that must never reach the Bot chat UI
/// (`<plan>…`, todo dumps, `in_progress` step lists, XML-ish tool traces).
pub(super) fn strip_model_scaffolding(raw: &str) -> String {
    static PLAN_BLOCK: OnceLock<Regex> = OnceLock::new();
    static PLAN_TAG: OnceLock<Regex> = OnceLock::new();
    static STEP_LINE: OnceLock<Regex> = OnceLock::new();
    let plan_block = PLAN_BLOCK.get_or_init(|| {
        Regex::new(r"(?is)<\s*plan\b[^>]*>.*?<\s*/\s*plan\s*>")
            .expect("plan block regex")
    });
    let plan_tag = PLAN_TAG.get_or_init(|| {
        Regex::new(r"(?is)</?\s*plan\b[^>]*>").expect("plan tag regex")
    });
    let step_line = STEP_LINE.get_or_init(|| {
        Regex::new(
            r"(?im)^\s*(?:[-*•]\s*)?(?:étape|step)\s*\d+\s*:\s*(?:pending|in_progress|completed|cancelled|skipped).*$",
        )
        .expect("step line regex")
    });

    let mut text = plan_block.replace_all(raw, " ").to_string();
    text = plan_tag.replace_all(&text, " ").to_string();
    // Drop leftover plan dumps without closing tags (Nemotron / local models).
    if let Some(idx) = text.to_ascii_lowercase().find("<plan") {
        text.truncate(idx);
    }
    let filtered = text
        .lines()
        .filter(|line| {
            let l = line.trim();
            if l.is_empty() {
                return true;
            }
            if step_line.is_match(l) {
                return false;
            }
            let lower = l.to_ascii_lowercase();
            if lower.contains("in_progress")
                && (lower.contains("étape") || lower.contains("step") || lower.contains("todo"))
            {
                return false;
            }
            true
        })
        .collect::<Vec<_>>()
        .join("\n");
    filtered
        .split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Final pass before posting anything into the Bot conversation.
pub(super) fn sanitize_bot_message(raw: &str) -> String {
    strip_model_scaffolding(raw).trim().to_string()
}

/// Suggested-tip publish body: keep one ask only.
pub(super) fn suggested_publish_body(title: &str, summary: &str) -> String {
    let clean_title = human_work_title(title);
    let summary = sanitize_bot_message(summary);
    if already_asks(&summary) {
        format!("**{clean_title}**\n\n{summary}")
    } else {
        format!(
            "**{clean_title}**\n\n{summary}\n\nTu veux que je m’en occupe, ou on précise d’abord ?"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_plan_scaffolding_from_bot_messages() {
        let raw = "Voici une offre correspondante – veux‑tu que je prépare le CV ?\n\n<plan> - Étape 1: in_progress – Lire le fichier de contexte - Étape 2: in_progress – Préparer le CV </plan>";
        let cleaned = sanitize_bot_message(raw);
        assert!(cleaned.contains("offre correspondante") || cleaned.contains("CV"));
        assert!(!cleaned.to_ascii_lowercase().contains("<plan"));
        assert!(!cleaned.to_ascii_lowercase().contains("in_progress"));
        assert!(!cleaned.contains("Étape 1"));
    }

    #[test]
    fn strips_e2e_and_tool_jargon_from_map_route_title() {
        let raw = "MAPROUTE-E2E-1756 Utilise bob-work-map-tools map_route : itinéraire à pied Tour Eiffel → Louvre. Une phrase avec km et minutes. Pas de sous-";
        let title = human_work_title(raw);
        assert!(!title.contains("MAPROUTE"));
        assert!(!title.contains("E2E"));
        assert!(!title.contains("bob-work"));
        assert!(!title.contains("map_route"));
        assert!(title.to_ascii_lowercase().contains("tour eiffel"));
        assert!(title.to_ascii_lowercase().contains("louvre"));
    }

    #[test]
    fn maps_model_unload_to_human_reason() {
        let detail = "État constaté : failed. Bob execution failed: Request aborted because model 'Qwen3.8-27B-4bit' is being unloaded [{\"message\":\"Bob execution failed: Request abor";
        let reason = human_blocker_reason(detail);
        assert!(reason.contains("modèle local") || reason.contains("indisponible"));
        assert!(!reason.contains("Qwen"));
        assert!(!reason.contains("[{"));
        assert!(!reason.contains("Bob execution"));
    }

    #[test]
    fn connector_setup_nags_are_suppressed() {
        assert!(is_connector_setup_nag(
            "Connecteur — MCP",
            "Je n’ai pas encore de connecteur MCP sous la main. Si tu en configures un dans Intégrations, je pourrai proposer des suites plus riches que la seule veille locale."
        ));
        assert!(is_connector_setup_nag(
            "Aucun connecteur",
            "Aucun connecteur MCP n’est configuré. Dis-moi lequel brancher."
        ));
        assert!(is_connector_setup_nag(
            "Intégration — github",
            "L’intégration github est disponible mais pas encore pleinement connectée. Veux-tu que je te guide pour la brancher ?"
        ));
        assert!(is_connector_setup_nag(
            "Réactiver le connecteur demo",
            "Le connecteur MCP demo est configuré mais désactivé. Veux-tu que je l’active ?"
        ));
        // Status evidence alone is not a user-facing setup lecture.
        assert!(!is_connector_setup_nag(
            "MCP · demo",
            "MCP connector « demo ». Transport: stdio. State: disabled. Config status: configured."
        ));
        assert!(!is_connector_setup_nag(
            "Veille offres — client final",
            "Je cherche 1–2 offres architecte solution chez des clients finaux."
        ));
        assert!(!is_connector_setup_nag(
            "Dossier déménagement",
            "Tu veux que je te prépare une checklist courte pour la visite de samedi ?"
        ));
    }

    #[test]
    fn product_meta_dot_work_is_suppressed() {
        assert!(is_product_meta_work(
            "Bob level 3",
            "Préparer la démo Dot : suggestions ambiantes depuis historique + connexions, sans maze de veilles."
        ));
        assert!(is_product_meta_work(
            "Prochaine étape — Bob level 3",
            "Sur Bob level 3 (« suggestions ambiantes »), je peux préparer une prochaine étape."
        ));
        assert!(is_product_meta_work("dots-parity watch", "signal.txt DOT_NOPROJ"));
        assert!(!is_product_meta_work(
            "Recherche emploi",
            "Offres architecte solution client final Île-de-France"
        ));
        assert!(!is_product_meta_work(
            "Dossier Alma / GRDF",
            "Petit point avant l’appel de demain — tu veux que je te prépare 3 questions ?"
        ));
    }

    #[test]
    fn ephemeral_e2e_blockers_are_suppressed() {
        let raw_title = "MAPROUTE-E2E-1756 Utilise bob-work-map-tools map_route : itinéraire à pied Tour Eiffel → Louvre";
        let detail = "État constaté : failed. Bob execution failed: Request aborted because model 'Qwen' is being unloaded [{";
        assert!(is_ephemeral_test_work(raw_title, detail));
        assert!(blocked_tip_copy(raw_title, detail).is_none());
    }

    #[test]
    fn telegram_and_geocode_smoke_are_suppressed() {
        assert!(is_ephemeral_test_work("Réponds juste : OK Telegram", "failed"));
        assert!(is_ephemeral_test_work(
            "Géocode Tour Eiffel. Une phrase. Pas de sous-agent.",
            "NoneType"
        ));
        assert!(is_ephemeral_test_work(
            "Utilise bob-work-map-tools : géocode Tour Eiffel Paris et donne les coordonnées en une phrase. Pas de sous-agent inutile.",
            "failed"
        ));
        assert!(is_ephemeral_test_work(
            "Utilise bob-work-map-tools map_route : itinéraire à pied Tour Eiffel → Louvre",
            "unload"
        ));
        assert!(blocked_tip_copy("Réponds juste : OK Telegram", "failed").is_none());
        assert!(blocked_tip_copy(
            "Géocode Tour Eiffel. Une phrase. Pas de sous-agent.",
            "failed"
        )
        .is_none());
    }

    #[test]
    fn real_non_smoke_blocker_still_humanizes() {
        let raw_title = "Préparer le brief client Acme pour lundi";
        let detail = "État constaté : failed. Bob execution failed: Request aborted because model 'Qwen3.8-27B-4bit' is being unloaded [{\"message\":\"Bob execution failed: Request abor";
        let (title, summary, _) = blocked_tip_copy(raw_title, detail).expect("tip");
        assert!(title.to_ascii_lowercase().contains("brief"));
        assert!(!summary.contains("État constaté"));
        assert!(!summary.contains("Qwen"));
        assert_eq!(summary.matches('?').count(), 1);
    }

    #[test]
    fn rejects_truncated_idea_excerpt_and_course_lab_subjects() {
        let bad = "Non, pas tout le projet. La checklist demande seulement que vous expliquiez les étapes… Le minimum 1. Faites l’";
        assert!(!usable_idea_excerpt(bad));
        let good = "On pourrait préparer le devis plomberie cuisine et le relancer lundi prochain.";
        assert!(usable_idea_excerpt(good));
        assert!(is_low_quality_history_idea(
            "Compléter le cours selon document",
            "On pourrait compléter le cours à partir du document et livrer la checklist minimale."
        ));
        assert!(!is_low_quality_history_idea(
            "Relancer le devis plomberie cuisine",
            good
        ));
    }

    #[test]
    fn idea_publish_stays_silent_on_course_lab_junk() {
        assert!(idea_publish_body(
            "Piste à reprendre — Compléter le cours selon document",
            Some("Compléter le cours selon document"),
            Some("cid-1"),
            "Je peux préparer la relance du devis plomberie pour lundi. Tu veux que je la prépare ?",
        )
        .is_none());
    }

    #[test]
    fn idea_publish_avoids_meta_and_duplicate_labels() {
        let body = idea_publish_body(
            "Piste à reprendre — Relancer le devis plomberie cuisine",
            Some("Relancer le devis plomberie cuisine"),
            Some("cid-1"),
            "Je peux préparer la relance du devis plomberie pour lundi. Tu veux que je la prépare ?",
        )
        .expect("body");
        assert!(!body.contains("Une piste évoquée"));
        assert!(!body.contains("Piste à reprendre — Piste"));
        assert!(!body.contains("pas une invention"));
        assert!(!body.contains('>'));
        assert!(body.contains("devis plomberie"));
        assert_eq!(body.matches('?').count(), 1);
    }

    #[test]
    fn suggested_body_does_not_stack_ctas() {
        let summary = "L’itinéraire n’a pas pu aboutir. Tu veux que je m’en occupe ?";
        let body = suggested_publish_body("Débloquer — itinéraire", summary);
        assert_eq!(body.matches('?').count(), 1);
        assert!(!body.contains("ou on précise d’abord"));
    }
}

#[cfg(test)]
mod useful_suggestion_tests {
    use super::*;
    #[test]
    fn an_old_topic_without_a_concrete_suggestion_stays_silent() {
        assert!(idea_publish_body("Devis plomberie",Some("Devis plomberie"),Some("origin"),"Dans cette conversation, une suite possible avait été évoquée. Toujours d’actualité ?").is_none());
        assert!(is_empty_nudge("Petit point sur le déménagement — tu veux que je te propose une suite courte ?"));
    }
}
