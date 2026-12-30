//! Dot / Bot is a **macOS desktop** surface (sidebar Bot / Moves chat).
//! Telegram is only a remote client for ordinary Bob chat and control —
//! never a destination for proactive tips, digests, job watch, or Bot hub UX.
use super::*;

/// User-facing copy when Telegram tries to open Dot / Bot.
pub(super) const DESKTOP_ONLY: &str = "\
**Dot / Bot — macOS uniquement**\n\
Les suggestions proactives, digests, veille et objectifs vivent dans Bob Work sur ce Mac \
(barre latérale → **Bot**).\n\
Telegram pilote le chat et le contrôle Bob à distance — pas Dot.";

pub(super) fn is_bot_conversation(db: &Database, cid: &str) -> bool {
    if cid.is_empty() {
        return false;
    }
    db.connection()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM moves_agents WHERE conversation_id=?1)",
            [cid],
            |r| r.get(0),
        )
        .unwrap_or(false)
}

/// Drop any Telegram subscriptions that pointed at Dot chats (legacy pairing).
pub(super) fn detach(app: &tauri::AppHandle) {
    let db = app.state::<Database>();
    let _ = db.connection().execute(
        "DELETE FROM telegram_conversations WHERE conversation_id IN (SELECT conversation_id FROM moves_agents)",
        [],
    );
}

/// Formerly auto-subscribed Bot chats for proactive relays. Now a no-op that
/// only cleans leftover Dot → Telegram mirrors.
pub(super) fn follow(app: &tauri::AppHandle, _pair: &Pair, _s: &Session) {
    detach(app);
}

pub(super) async fn explain(
    api: &TelegramApi,
    pair: &Pair,
    s: &mut Session,
) -> AppResult<()> {
    let rows = vec![vec![s.button(pair, "⌂ Accueil", Action::Menu("accueil".into()))]];
    api.say(pair.chat, DESKTOP_ONLY, keyboard(rows)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::moves::chat as bot;

    #[test]
    fn bot_agent_chats_are_identified_and_never_stay_subscribed() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::new(&tmp.path().join("t.sqlite")).unwrap();
        db.run_migrations().unwrap();
        let primary = bot::ensure_primary(&db).unwrap();
        assert!(is_bot_conversation(&db, &primary.conversation_id));
        assert!(!is_bot_conversation(&db, "ordinary-chat"));

        db.connection()
            .execute(
                "INSERT INTO telegram_conversations(conversation_id,generation,subscribed_at) VALUES(?1,1,?2)",
                rusqlite::params![
                    primary.conversation_id,
                    chrono::Utc::now().to_rfc3339()
                ],
            )
            .unwrap();
        // Simulate detach without AppHandle: same SQL.
        db.connection()
            .execute(
                "DELETE FROM telegram_conversations WHERE conversation_id IN (SELECT conversation_id FROM moves_agents)",
                [],
            )
            .unwrap();
        let still: bool = db
            .connection()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM telegram_conversations WHERE conversation_id=?1)",
                [&primary.conversation_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!still, "Dot chats must not remain Telegram-subscribed");
    }

    #[test]
    fn tip_delivery_keys_do_not_target_telegram() {
        // Desktop tips land in moves_deliveries + messages. Telegram mirrors use
        // telegram_conversations / telegram_deliveries — Dot must never create those.
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::new(&tmp.path().join("t.sqlite")).unwrap();
        db.run_migrations().unwrap();
        let primary = bot::ensure_primary(&db).unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        let mid = "msg-dot-tip";
        db.connection()
            .execute(
                "INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES(?1,?2,'assistant',?3,?4)",
                rusqlite::params![mid, primary.conversation_id, "Conseil Dot — macOS only.", now],
            )
            .unwrap();
        db.connection()
            .execute(
                "INSERT INTO moves_deliveries(id,conversation_id,move_id,message_id,created_at) VALUES(?1,?2,NULL,?3,?4)",
                rusqlite::params!["tip:desktop-only-test", primary.conversation_id, mid, now],
            )
            .unwrap();
        assert!(!is_bot_conversation(&db, "other"));
        assert!(is_bot_conversation(&db, &primary.conversation_id));
        let tg: bool = db
            .connection()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM telegram_deliveries)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!tg, "Bot tip delivery must not enqueue Telegram deliveries");
        let mirrored: bool = db
            .connection()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM telegram_conversations WHERE conversation_id=?1)",
                [&primary.conversation_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!mirrored, "a Dot tip must not subscribe that chat to Telegram");
    }

    #[test]
    fn desktop_only_copy_names_macos_bot_not_telegram_launch() {
        assert!(DESKTOP_ONLY.contains("macOS"));
        assert!(DESKTOP_ONLY.contains("Bot"));
        assert!(!DESKTOP_ONLY.contains("/bot"));
        assert!(!DESKTOP_ONLY.contains("Lancer"));
    }
}
