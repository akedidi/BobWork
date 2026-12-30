//! Human-facing names and navigation. Resource IDs and route names stay internal.
use super::*;

pub(super) fn compact(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    format!(
        "{}…",
        text.chars()
            .take(limit.saturating_sub(1))
            .collect::<String>()
            .trim_end()
    )
}
pub(super) fn topic(text: &str) -> String {
    compact(
        &text
            .split_whitespace()
            .filter(|word| {
                ![
                    "@plugin:",
                    "@skill:",
                    "@mcp:",
                    "@db:",
                    "@integration:",
                    "@agent:",
                    "@team:",
                    "@workflow:",
                    "@api:",
                ]
                .iter()
                .any(|p| word.starts_with(p))
            })
            .collect::<Vec<_>>()
            .join(" "),
        90,
    )
}
pub(super) fn subject(text: &str) -> String {
    let text = topic(text);
    let mut subject = text.as_str();
    let mut test_heading = false;
    for prefix in ["TEST ", "Test ", "test "] {
        if let Some(rest) = subject.strip_prefix(prefix) {
            subject = rest;
            test_heading = true;
            break;
        }
    }
    let end = subject.find(". ").unwrap_or(subject.len());
    subject = &subject[..end];
    if let Some((heading, _)) = subject.split_once(" : ") {
        if test_heading && heading.chars().count() >= 6 {
            subject = heading;
        }
    }
    if test_heading {
        loop {
            let mut removed = false;
            for prefix in ["réel ", "réelle ", "de ", "du "] {
                if let Some(rest) = subject.strip_prefix(prefix) {
                    subject = rest;
                    removed = true;
                    break;
                }
            }
            if !removed {
                break;
            }
        }
    }
    let subject = compact(subject, 64);
    if !subject.is_empty()
        && subject
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(|c| c.is_uppercase())
    {
        let lower = subject.to_lowercase();
        let mut chars = lower.chars();
        return chars
            .next()
            .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
            .unwrap_or_default();
    }
    let mut chars = subject.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}
pub(super) fn reasoning(value: &str) -> &str {
    match value {
        "low" => "Faible",
        "high" => "Élevé",
        _ => "Moyen",
    }
}
pub(super) fn permission(value: &str) -> &str {
    match value {
        "read" => "Lire",
        "edit" => "Modifier",
        "execute" => "Exécuter",
        "mcp" => "MCP",
        "skill" => "Skills",
        "todo" => "Plan",
        "subtask" => "Sous-tâches",
        "subagent" => "Sous-agents",
        "mode" => "Mode",
        _ => value,
    }
}
pub(super) fn conversation_title(c: &Value) -> String {
    let title = c["title"].as_str().unwrap_or("").trim();
    if !matches!(
        title,
        "" | "Telegram"
            | "Nouvelle conversation"
            | "Nouveau chat"
            | "New conversation"
            | "Nueva conversación"
    ) {
        return title.into();
    }
    let first = c["firstUserMessage"]
        .as_str()
        .map(subject)
        .unwrap_or_default();
    if first.is_empty() {
        "Conversation sans message".into()
    } else {
        first
    }
}
pub(super) fn stored_title(db: &Database, conversation: &str) -> String {
    let (title,first):(String,Option<String>)=db.connection().query_row(
        "SELECT c.title,(SELECT substr(content,1,600) FROM messages WHERE conversation_id=c.id AND author='user' ORDER BY created_at,id LIMIT 1) FROM conversations c WHERE c.id=?1",
        [conversation],|row|Ok((row.get(0)?,row.get(1)?))).unwrap_or_else(|_|("Conversation".into(),None));
    conversation_title(&json!({"title":title,"firstUserMessage":first}))
}
pub(super) fn when(stamp: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|d| {
            d.with_timezone(&chrono_tz::Europe::Paris)
                .format("%d/%m %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "date non disponible".into())
}
pub(super) fn state(value: &str) -> &str {
    match value {
        "starting" => "Démarrage",
        "running" => "En cours",
        "queued" => "En attente",
        "awaiting_info" => "Réponse attendue",
        "awaiting_approval" => "À approuver",
        "paused" => "En pause",
        "completed" => "Terminé",
        "failed" => "Échec",
        "cancelled" => "Arrêté",
        "active" => "Active",
        "sent" => "Envoyé",
        "valid" | "passed" => "Vérifié",
        "pending" => "À vérifier",
        "invalid" => "À corriger",
        _ => "État non disponible",
    }
}
pub(super) fn mode(value: &str) -> &str {
    match value {
        "auto" => "Automatique",
        "ask" => "Question",
        "plan" => "Planification",
        "orchestrator" => "Orchestration",
        "agent" | "general_work" => "Agent",
        _ => value,
    }
}
pub(super) fn family(kind: &str) -> &str {
    match kind {
        "plugins" => "Plugins",
        "skills" => "Skills",
        "mcpServers" => "MCP",
        "dbConnections" => "Bases",
        "integrations" => "Intégrations",
        "capabilities" => "Agents",
        "apis" => "API",
        _ => "Outils",
    }
}
pub(super) fn title(page: &str) -> &str {
    let base = page.split(['?', '~', '@']).next().unwrap_or(page);
    match base {
        "accueil" => "Accueil",
        "conversations" => "Conversations",
        "archives" => "Archives",
        "projets" => "Projets",
        "projet-conversations" => "Conversations",
        "projet-taches" => "Activité",
        "projet-fichiers" => "Fichiers",
        "taches" => "Activité",
        "accords" => "À approuver",
        "planifie" => "Planning",
        "fichiers" | "fichiers-suite" => "Fichiers",
        "fichiers-types" => "Type",
        "fichiers-categorie" => "Fichiers",
        "fichiers-recherche" => "Recherche",
        "composeur" => "Harnais",
        "fournisseurs" => "Moteur",
        "modes" => "Mode",
        "modeles" => "Modèle",
        "raisonnement" => "Raisonnement",
        "capacites" => "Outils",
        "extensions" => "Extensions",
        "commandes" => "Commandes",
        "reglages" => "Réglages",
        "langue" => "Langue",
        "recherche" => "Recherche",
        "pieces-jointes" => "Pièces jointes",
        "file-attente" => "File d’attente",
        "journal" => "Journal",
        "executions" => "Exécutions",
        "bot" => "Bot",
        "bot-suggestions" => "Suggestions",
        "bot-travaux" => "Travaux",
        "bot-rappels" => "Rappels",
        "bot-responsabilites" => "Objectifs",
        "bot-agents" => "Agents",
        _ if base.starts_with("selection-") => family(base.trim_start_matches("selection-")),
        _ if base.starts_with("gestion-") => family(base.trim_start_matches("gestion-")),
        _ => "Options",
    }
}
pub(super) fn heading(page: &str) -> String {
    let help=match page.split(['?','~','@']).next().unwrap_or(page) {
        "conversations"=>"Touchez un échange pour le reprendre.",
        "archives"=>"Restaurez ou consultez un échange archivé.",
        "projets"=>"Conversations, activité et fichiers par projet.",
        "taches"=>"Travaux en cours et terminés.",
        "fichiers"=>"Fichiers produits par Bob.",
        "planifie"=>"Travaux planifiés sur votre Mac.",
        "fournisseurs"=>"Moteurs déjà configurés sur le Mac.",
        "modes"=>"Comment Bob traite vos prochains messages.",
        "raisonnement"=>"Plus élevé = plus long.",
        "capacites"=>"Outils cochés pour vos prochains messages.",
        "extensions"=>"Activez, désactivez ou marquez en favori.",
        "commandes"=>"Choisissez une commande, puis envoyez ses infos.",
        _=>"",
    };
    format!(
        "**{}**{}{}",
        title(page),
        if help.is_empty() { "" } else { "\n" },
        help
    )
}
pub(super) fn parent(page: &str) -> &str {
    let base = page.split(['?', '~', '@']).next().unwrap_or(page);
    match base {
        "archives" | "recherche" => "conversations",
        "fournisseurs" | "modes" | "modeles" | "raisonnement" | "capacites" | "commandes"
        | "pieces-jointes" | "file-attente" => "composeur",
        "langue" => "reglages",
        "extensions" => "composeur",
        "bot-suggestions" | "bot-travaux" | "bot-rappels" | "bot-responsabilites"
        | "bot-agents" => "bot",
        _ if base.starts_with("selection-") => "capacites",
        _ if base.starts_with("gestion-") => "extensions",
        _ if base.starts_with("fichiers-") => "fichiers",
        _ if base.starts_with("projet-") => "projets",
        _ => "accueil",
    }
}
pub(super) fn resource_name(v: &Value) -> String {
    let raw = label(v);
    let (prefix, name) = raw
        .strip_prefix("✓ ")
        .map(|s| ("✓ ", s))
        .unwrap_or(("", raw));
    format!(
        "{prefix}{}",
        match name {
            "bob-work-map-tools" => "Cartes et itinéraires",
            "bob-work-chrome-control" => "Onglets Chrome",
            "bob-work-codegraph" => "Analyse du code",
            _ => name,
        }
    )
}
pub(super) fn item(page: &str, v: &Value, index: usize) -> String {
    if page == "taches" || page.starts_with("taches~") || page.starts_with("projet-taches?") {
        return format!(
            "{} · {} · {}",
            index + 1,
            state(v["state"].as_str().unwrap_or("")),
            compact(&subject(label(v)), 28)
        );
    }
    if page == "planifie" {
        return format!(
            "{} · {} · {}",
            index + 1,
            compact(label(v), 30),
            state(v["state"].as_str().unwrap_or(""))
        );
    }
    if page.starts_with("fichiers") || page.starts_with("projet-fichiers?") {
        return format!(
            "{} · {}",
            index + 1,
            compact(v["fileName"].as_str().unwrap_or(label(v)), 47)
        );
    }
    if page.starts_with("gestion-") {
        let status = if page.starts_with("gestion-integrations") {
            if v["connected"] == true {
                "Connecté"
            } else {
                "À connecter"
            }
        } else if v["enabled"] == true {
            "Actif"
        } else {
            "Désactivé"
        };
        return format!("{} · {}", compact(&resource_name(v), 36), status);
    }
    compact(&resource_name(v), 55)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generic_chat_titles_become_topics_and_custom_titles_are_preserved() {
        let c = json!({"title":"Telegram","firstUserMessage":"@mcp:maps\nTrouve un itinéraire vers Paris"});
        assert_eq!(conversation_title(&c), "Trouve un itinéraire vers Paris");
        assert_eq!(
            conversation_title(&json!({"title":"Essais Dots","firstUserMessage":"autre"})),
            "Essais Dots"
        );
        assert_eq!(
            conversation_title(&json!({"title":"Telegram"})),
            "Conversation sans message"
        );
    }
    #[test]
    fn every_menu_family_has_a_human_title_and_parent() {
        for page in [
            "recherche?TEST+CARTE",
            "selection-mcpServers?maps",
            "gestion-skills~favorites",
            "fichiers-suite?cursor%3Dprivate",
            "projet-taches?internal-id",
            "executions?uuid",
            "modeles?claude",
        ] {
            let title = heading(page);
            for leaked in [
                "internal-id",
                "uuid",
                "cursor%3D",
                "mcpServers",
                "TEST+CARTE",
            ] {
                assert!(!title.contains(leaked));
            }
            assert_ne!(title, "**Options**");
            assert!(!parent(page).is_empty());
        }
        assert_eq!(parent("selection-skills~favorites?q=x"), "capacites");
    }
    #[test]
    fn timestamps_use_paris_including_summer_time() {
        assert_eq!(when("2026-12-14T14:00:00Z"), "14/12 15:00");
        assert_eq!(when("2026-07-14T14:00:00Z"), "14/07 16:00");
        assert!(compact(&"🙂".repeat(100), 55).chars().count() <= 55);
    }
    #[test]
    fn old_test_placeholders_get_short_subjects_without_losing_normal_prompt_context() {
        assert_eq!(
            subject("TEST FLUX FINAL : sans outil écris 25 lignes"),
            "Flux final"
        );
        assert_eq!(
            subject("@plugin:visualize Test de transport graphique assisté. Ne recherche rien"),
            "Transport graphique assisté"
        );
        assert_eq!(
            subject("Analyse : chiffres de ventes du trimestre"),
            "Analyse : chiffres de ventes du trimestre"
        );
    }
    #[test]
    fn final_reply_title_uses_the_same_subject_as_the_conversation_list() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::new(&tmp.path().join("test.sqlite")).unwrap();
        db.run_migrations().unwrap();
        let service = crate::services::conversation::ConversationService::new();
        let c = service
            .create(
                &db,
                crate::models::conversation::CreateConversationInput {
                    project_id: None,
                    title: "Telegram".into(),
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: None,
                },
            )
            .unwrap();
        service
            .add_message(
                &db,
                crate::models::conversation::AddMessageInput {
                    conversation_id: c.id.clone(),
                    author: "user".into(),
                    content: "@plugin:demo Préparer un budget de lancement".into(),
                    attachments: None,
                    sources: None,
                },
            )
            .unwrap();
        assert_eq!(stored_title(&db, &c.id), "Préparer un budget de lancement");
        service.update_title(&db, &c.id, "Réunion client").unwrap();
        assert_eq!(stored_title(&db, &c.id), "Réunion client");
    }
}
