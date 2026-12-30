//! Control labels only. Model replies, user names, filenames and tool data
//! are never passed through the UI translator.
use super::*;
use std::sync::OnceLock;
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub all_notifications: bool,
    /// Legacy: Dot never relays to Telegram; kept for preference JSON compatibility.
    pub bot_muted: bool,
    pub since: String,
    pub unread: HashMap<String, usize>,
}
pub(super) fn load_preferences(db: &Database, generation: i64) -> Preferences {
    let raw: Option<String> = db
        .connection()
        .query_row(
            "SELECT value FROM settings WHERE key=?1",
            [format!("telegram_client_{generation}")],
            |r| r.get(0),
        )
        .ok();
    raw.and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}
pub(super) fn save_preferences(
    db: &Database,
    generation: i64,
    prefs: &Preferences,
) -> AppResult<()> {
    db.connection().execute("INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",rusqlite::params![format!("telegram_client_{generation}"),serde_json::to_string(prefs)?,chrono::Utc::now().to_rfc3339()])?;
    Ok(())
}
pub(super) fn global_allowed(prefs: &Preferences, stamp: &str) -> bool {
    prefs.all_notifications
        && chrono::DateTime::parse_from_rfc3339(stamp)
            .ok()
            .zip(chrono::DateTime::parse_from_rfc3339(&prefs.since).ok())
            .is_some_and(|(time, since)| time >= since)
}
fn catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../resources/telegram-controls.json"))
            .expect("control translations")
    })
}
fn lookup(language: &str, source: &str) -> Option<String> {
    catalog()[source][language].as_str().map(str::to_owned)
}
fn strip_count_suffix(source: &str) -> Option<(&str, &str)> {
    let (base, rest) = source.rsplit_once(" (")?;
    let digits = rest.strip_suffix(')')?;
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        Some((base, digits))
    } else {
        None
    }
}
pub(super) fn text(language: &str, source: &str) -> String {
    if language == "fr" || source.is_empty() {
        return source.into();
    }
    if let Some(value) = lookup(language, source) {
        return value;
    }
    let (prefix, label) = source
        .split_once(' ')
        .filter(|(p, _)| p.chars().any(|c| !c.is_ascii_alphanumeric()) && !p.contains('<'))
        .unwrap_or(("", source));
    if !prefix.is_empty() {
        if let Some(value) = lookup(language, label) {
            return format!("{prefix} {value}");
        }
        if let Some((base, count)) = strip_count_suffix(label) {
            if let Some(value) = lookup(language, base) {
                return format!("{prefix} {value} ({count})");
            }
        }
    }
    if let Some((base, count)) = strip_count_suffix(source) {
        if let Some(value) = lookup(language, base) {
            return format!("{value} ({count})");
        }
        let translated = text(language, base);
        if translated != base {
            return format!("{translated} ({count})");
        }
    }
    source.into()
}
/// Translate menu chrome headings line by line. Dynamic values stay as-is.
pub(super) fn chrome(language: &str, source: &str) -> String {
    if language == "fr" {
        return source.into();
    }
    source
        .lines()
        .map(|line| chrome_line(language, line))
        .collect::<Vec<_>>()
        .join("\n")
}
fn chrome_line(language: &str, line: &str) -> String {
    let trimmed = line.trim_end();
    if trimmed.is_empty() {
        return line.into();
    }
    let translated = text(language, trimmed);
    if translated != trimmed {
        return translated;
    }
    if let Some(inner) = trimmed
        .strip_prefix("**")
        .and_then(|s| s.strip_suffix("**"))
    {
        let title = text(language, inner);
        if title != inner {
            return format!("**{title}**");
        }
        if let Some((emoji, rest)) = inner.split_once(' ') {
            if emoji.chars().any(|c| !c.is_ascii_alphanumeric()) {
                let title = text(language, rest);
                if title != rest {
                    return format!("**{emoji} {title}**");
                }
            }
        }
    }
    if let Some((label, value)) = trimmed.split_once(" : ") {
        let stars = label.starts_with("**") && label.ends_with("**");
        let clean = label.trim_matches('*');
        let title = text(language, clean);
        if title != clean {
            return if stars {
                format!("**{title}** : {value}")
            } else {
                format!("{title} : {value}")
            };
        }
    }
    if let Some((left, right)) = trimmed.split_once(" · ") {
        let left_t = text(language, left);
        if left_t != left {
            return format!("{left_t} · {right}");
        }
    }
    trimmed.into()
}
pub(super) fn load(db: &Database) -> String {
    let value: Option<String> = db
        .connection()
        .query_row(
            "SELECT value FROM settings WHERE key='telegram_ui_language'",
            [],
            |r| r.get(0),
        )
        .ok();
    value
        .and_then(|v| serde_json::from_str::<String>(&v).ok())
        .filter(|v| matches!(v.as_str(), "fr" | "en" | "es"))
        .unwrap_or_else(|| "fr".into())
}
pub(super) fn save(db: &Database, language: &str) -> AppResult<()> {
    if !matches!(language, "fr" | "en" | "es") {
        return Err(auth::invalid());
    }
    db.connection().execute(
        "INSERT INTO settings(key,value,updated_at) VALUES('telegram_ui_language',?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
        rusqlite::params![serde_json::to_string(language)?, chrono::Utc::now().to_rfc3339()],
    )?;
    Ok(())
}
pub(super) fn slash_commands(language: &str) -> Value {
    json!([
        {"command": "menu", "description": text(language, "Accueil")},
        {"command": "nouveau", "description": text(language, "Nouveau chat")},
        {"command": "conversations", "description": text(language, "Conversations")},
        {"command": "statut", "description": text(language, "Statut Bob Work")},
        {"command": "travaux", "description": text(language, "Activité")},
        {"command": "approbations", "description": text(language, "À approuver")},
        {"command": "projets", "description": text(language, "Projets")},
        {"command": "fichiers", "description": text(language, "Fichiers")},
        {"command": "assistant", "description": text(language, "Harnais")},
        {"command": "reglages", "description": text(language, "Réglages")}
    ])
}
pub(super) fn confirmation(language: &str, source: &str) -> String {
    source
        .lines()
        .enumerate()
        .map(|(i, line)| {
            if i < 2 {
                return text(language, line.trim_matches('*'))
                    .chars()
                    .collect::<String>();
            }
            if let Some((label, value)) = line.split_once("** : ") {
                return format!(
                    "**{}** : {value}",
                    text(language, label.trim_start_matches('*'))
                );
            }
            line.into()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmation_translates_labels_without_changing_user_values() {
        let out=confirmation("en","**Vérifiez avant de confirmer**\nAutoriser\n**Nom** : Annuler\n**Durée** : Une seule fois");
        assert!(out.contains("Review before confirming"));
        assert!(out.contains("**Name** : Annuler"));
        assert_eq!(text("es", "Annuler"), "Cancelar");
    }
    #[test]
    fn notifications_are_opt_in_future_only_and_bound_to_the_pair_generation() {
        let temp = tempfile::tempdir().unwrap();
        let db = Database::new(&temp.path().join("test.sqlite")).unwrap();
        db.run_migrations().unwrap();
        let mut prefs = load_preferences(&db, 1);
        assert!(!prefs.all_notifications);
        prefs.all_notifications = true;
        prefs.since = "2026-12-14T12:00:00Z".into();
        prefs.unread.insert("chat".into(), 2);
        save_preferences(&db, 1, &prefs).unwrap();
        let saved = load_preferences(&db, 1);
        assert!(!global_allowed(&saved, "2026-12-14T11:59:59Z"));
        assert!(!global_allowed(&saved, "invalid"));
        assert!(global_allowed(&saved, "2026-12-14T13:00:00+01:00"));
        assert_eq!(saved.unread["chat"], 2);
        assert!(!load_preferences(&db, 2).all_notifications);
        assert!(load_preferences(&db, 2).unread.is_empty());
    }
    #[test]
    fn language_defaults_to_french_and_persists_fr_en_es() {
        let temp = tempfile::tempdir().unwrap();
        let db = Database::new(&temp.path().join("test.sqlite")).unwrap();
        db.run_migrations().unwrap();
        assert_eq!(load(&db), "fr");
        save(&db, "en").unwrap();
        assert_eq!(load(&db), "en");
        save(&db, "es").unwrap();
        assert_eq!(load(&db), "es");
        assert!(save(&db, "de").is_err());
    }
    #[test]
    fn home_chrome_and_slash_commands_cover_fr_en_es() {
        assert_eq!(text("en", "💬 Conversations"), "💬 Conversations");
        assert_eq!(text("es", "💬 Conversations"), "💬 Conversaciones");
        assert_eq!(text("en", "⌂ Accueil"), "⌂ Home");
        assert_eq!(text("es", "⌂ Accueil"), "⌂ Inicio");
        assert_eq!(text("en", "⚙️ Réglages"), "⚙️ Settings");
        assert_eq!(text("es", "⚙️ Réglages"), "⚙️ Ajustes");
        assert_eq!(text("en", "🎛 Harnais"), "🎛 Harness");
        assert_eq!(text("es", "🎛 Harnais"), "🎛 Arnés");
        assert_eq!(text("fr", "Harnais"), "Harnais");
        assert_eq!(
            text(
                "en",
                "Écrivez ici pour parler à Bob. Accueil = navigation. Dot / Bot (suggestions) reste sur macOS."
            ),
            "Write here to talk to Bob. Home = navigation. Dot / Bot (suggestions) stays on macOS."
        );
        assert_eq!(
            text(
                "es",
                "Écrivez ici pour parler à Bob. Accueil = navigation. Dot / Bot (suggestions) reste sur macOS."
            ),
            "Escriba aquí para hablar con Bob. Inicio = navegación. Dot / Bot (sugerencias) permanece en macOS."
        );
        for language in ["fr", "en", "es"] {
            let commands = slash_commands(language);
            let descriptions = commands
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["description"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>();
            let names = commands
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["command"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>();
            assert!(descriptions.contains(&text(language, "Accueil")));
            assert!(descriptions.contains(&text(language, "Réglages")));
            assert!(descriptions.contains(&text(language, "Statut Bob Work")));
            assert!(!names.iter().any(|n| n == "bot"));
            assert!(descriptions.iter().all(|d| !d.is_empty()));
        }
        let heading = chrome(
            "en",
            "**Réglages**\nAssistant : IBM Bob\nTouchez un échange pour le reprendre.",
        );
        assert!(heading.contains("**Settings**"));
        assert!(heading.contains("Assistant : IBM Bob"));
        assert!(heading.contains("Tap a chat to resume."));
    }
    #[test]
    fn catalog_covers_primary_menu_chrome_for_en_and_es() {
        let keys = [
            "Accueil",
            "Nouveau chat",
            "Conversations",
            "Activité",
            "À approuver",
            "Projets",
            "Fichiers",
            "Harnais",
            "Réglages",
            "Statut Bob Work",
            "📊 Statut Bob Work",
            "Langue",
            "Français",
            "Anglais",
            "Espagnol",
            "Planning",
            "Archives",
            "＋ Nouveau chat",
            "Écrivez ici pour parler à Bob. Accueil = navigation. Dot / Bot (suggestions) reste sur macOS.",
            "Aucune conversation sélectionnée",
            "Oui",
            "Non",
            "Touchez un échange pour le reprendre.",
            "Travaux en cours et terminés.",
        ];
        for key in keys {
            assert!(
                lookup("en", key).is_some(),
                "missing en for {key:?}"
            );
            assert!(
                lookup("es", key).is_some(),
                "missing es for {key:?}"
            );
            assert!(!lookup("en", key).unwrap().is_empty());
            assert!(!lookup("es", key).unwrap().is_empty());
        }
    }
}
