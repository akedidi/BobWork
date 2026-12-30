use super::{auth, render, TelegramService};
#[test]
fn stop_includes_an_active_permission_resume_even_if_its_last_state_is_cancelled() {
    let active=std::collections::HashSet::from(["current".to_string()]);
    let task=serde_json::json!({"id":"current","conversationId":"chat","state":"cancelled"});
    assert!(super::connector::stoppable_task(&task,Some("chat"),&active));
    assert!(!super::connector::stoppable_task(&task,Some("other"),&active));
    assert!(!super::connector::stoppable_task(&task,Some("chat"),&std::collections::HashSet::new()));
}
#[test]
fn rendering_escapes_html_and_unsafe_links() {
    let out=render::rich_chunks("**Titre**\n\n<script>alert(1)</script>\n\n[bad](javascript:alert) [good](https://example.com)").join("");
    assert!(out.contains("<b>Titre</b>"));
    assert!(!out.contains("<script>"));
    assert!(!out.contains("href=\"javascript:"));
    assert!(out.contains("href=\"https://example.com\""));
}
#[test]
fn long_unicode_output_is_split_without_broken_tags_or_entities() {
    let input = format!("```\n{}\n```", "🙂 <&> ".repeat(2000));
    let chunks = render::rich_chunks(&input);
    assert!(chunks.len() > 2);
    assert!(chunks.iter().all(|s| s.encode_utf16().count() <= 3500));
    assert!(chunks
        .iter()
        .all(|s| !s.contains("<pre>") && !s.contains("</pre>")));
    assert!(chunks.join("").contains("&lt;&amp;&gt;"));
}
#[test]
fn rich_paragraph_chunks_preserve_formatting() {
    let input = (0..200)
        .map(|_| "**Un résultat** et du `code`.\n\n")
        .collect::<String>();
    let chunks = render::rich_chunks(&input);
    assert!(chunks.len() > 1);
    for c in chunks {
        assert!(c.encode_utf16().count() <= 3500);
        assert_eq!(c.matches("<b>").count(), c.matches("</b>").count());
        assert_eq!(c.matches("<code>").count(), c.matches("</code>").count());
    }
}
#[test]
fn fresh_database_keeps_telegram_off_and_claims_updates_once() {
    let temp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::new(&temp.path().join("db.sqlite")).unwrap();
    db.run_migrations().unwrap();
    assert!(!TelegramService::enabled(&db));
    assert!(TelegramService::pair(&db).unwrap().is_none());
    db.connection()
        .execute("UPDATE telegram_remote SET enabled=1", [])
        .unwrap();
    let claim = || {
        db.connection().execute("UPDATE telegram_remote SET update_offset=11 WHERE id=1 AND update_offset<=10 AND enabled=1",[]).unwrap()
    };
    assert_eq!(claim(), 1);
    assert_eq!(claim(), 0);
}

#[test]
fn pairing_codes_are_unpredictable_and_only_their_digest_is_compared() {
    let a = auth::random_token();
    let b = auth::random_token();
    assert_ne!(a, b);
    assert!(a.len() >= 32);
    assert!(auth::equal(&auth::digest(&a), &auth::digest(&a)));
    assert!(!auth::equal(&auth::digest(&a), &auth::digest(&b)));
}
#[test]
fn wide_tables_become_readable_records_without_losing_long_values() {
    let detail = "une valeur longue à conserver intégralement même au-delà de quarante caractères";
    let out =
        render::rich_chunks(&format!("| Sujet | État |\n|---|---|\n| A | {detail} |")).join("");
    assert!(!out.contains("<pre>"));
    assert!(out.contains("<b>A</b>"));
    assert!(out.contains("État :"));
    assert!(out.contains(detail));
    assert!(!out.contains("<table>"));
}

#[test]
fn compact_tables_remain_aligned_without_literal_markdown_stars() {
    let out=render::rich_chunks("| Mois | CA |\n|---|---|\n| **Octobre** | **920 €** |").join("");
    assert!(out.contains("<pre>")); assert!(out.contains("Octobre")); assert!(!out.contains("**"));
}

#[test]
fn financial_tables_preserve_bold_totals_in_mobile_records() {
    let out=render::rich_chunks("| Mois | Quantité | CA (€) | Marge (€) | Taux |\n|---|---|---|---|---|\n| **TOTAL** | 41 | **4 080** | **1 945** | 47,67 % |").join("");
    assert!(!out.contains("<pre>")); assert!(out.contains("<b>TOTAL</b>"));
    assert!(out.contains("CA (€) : <b>4 080</b>")); assert!(out.contains("Marge (€) : <b>1 945</b>"));
}

#[test]
fn pairing_expires_and_caps_wrong_attempts() {
    use std::time::{Duration, Instant};
    let mut p = super::Pairing {
        hash: auth::digest("right"),
        expires: Instant::now() + Duration::from_secs(60),
        attempts: 0,
    };
    for _ in 0..20 {
        assert!(p.verify("wrong").is_err());
    }
    assert!(p.verify("right").is_err());
    let mut old = super::Pairing {
        hash: auth::digest("right"),
        expires: Instant::now() - Duration::from_secs(1),
        attempts: 0,
    };
    assert!(old.verify("right").is_err());
}
