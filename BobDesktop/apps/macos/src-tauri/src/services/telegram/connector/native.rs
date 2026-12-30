//! Native Telegram menus and conversational forms. No browser, public URL or
//! model is involved in interpreting a control or an approval.
use super::*;
#[derive(Clone)]
pub(super) enum InputKind {
    Text,
    Choices(Vec<(String, Value)>),
    Multiple(Vec<(String, Value)>),
}
#[derive(Clone)]
pub(super) struct Field {
    key: String,
    label: String,
    kind: InputKind,
    optional: bool,
}
#[derive(Clone)]
pub(super) struct Form {
    id: String,
    title: String,
    method: String,
    path: String,
    body: Value,
    fields: Vec<Field>,
    index: usize,
    choice_offset: usize,
}
pub(super) fn text(key: &str, label: &str) -> Field {
    Field {
        key: key.into(),
        label: label.into(),
        kind: InputKind::Text,
        optional: false,
    }
}
fn optional(key: &str, label: &str) -> Field {
    Field {
        optional: true,
        ..text(key, label)
    }
}
fn choices(key: &str, label: &str, values: Vec<(String, Value)>) -> Field {
    Field {
        key: key.into(),
        label: label.into(),
        kind: InputKind::Choices(values),
        optional: false,
    }
}
fn boolean(key: &str, label: &str) -> Field {
    choices(
        key,
        label,
        vec![("Oui".into(), json!(true)), ("Non".into(), json!(false))],
    )
}
pub(super) fn form(
    title: &str,
    method: &str,
    path: &str,
    body: Value,
    fields: Vec<Field>,
) -> Action {
    Action::Form(Form {
        id: auth::random_token(),
        title: title.into(),
        method: method.into(),
        path: path.into(),
        body,
        fields,
        index: 0,
        choice_offset: 0,
    })
}
fn row(s: &mut Session, p: &Pair, title: &str, a: Action) -> Vec<Value> {
    vec![s.button(p, title, a)]
}
fn nav(s: &mut Session, p: &Pair, rows: &mut Vec<Vec<Value>>) {
    rows.push(row(s, p, "⌂ Accueil", Action::Menu("accueil".into())));
}
fn back(s: &mut Session, p: &Pair, rows: &mut Vec<Vec<Value>>, title: &str, action: Action) {
    rows.push(row(s, p, &format!("‹ {title}"), action));
    nav(s, p, rows);
}
fn page_nav(s: &mut Session, p: &Pair, rows: &mut Vec<Vec<Value>>, page: &str) {
    if page == "conversations" {
        rows.push(vec![
            s.button(p, "Archives", Action::Menu("archives".into())),
            s.button(p, "⌂ Accueil", Action::Menu("accueil".into())),
        ]);
        return;
    }
    if let Some((family, id)) = page.split_once('?') {
        if family.starts_with("projet-") {
            back(
                s,
                p,
                rows,
                "Projet",
                Action::View("project".into(), id.into()),
            );
            return;
        }
        if family == "journal" {
            back(s, p, rows, "Travail", Action::Task(id.into()));
            return;
        }
        if family == "executions" {
            back(
                s,
                p,
                rows,
                "Planning",
                Action::View("schedule".into(), id.into()),
            );
            return;
        }
    }
    let parent = presentation::parent(page);
    if parent == "accueil" {
        nav(s, p, rows);
    } else {
        back(
            s,
            p,
            rows,
            presentation::title(parent),
            Action::Menu(parent.into()),
        );
    }
}
pub(super) fn conversation_values(data: &Value) -> Vec<Value> {
    items(data, "conversations")
        .into_iter()
        .map(|entry| {
            let mut c = entry["conversation"].clone();
            for key in [
                "firstUserMessage",
                "lastMessagePreview",
                "lastMessageAt",
                "messageCount",
                "projectName",
                "taskState",
                "matchSnippet",
            ] {
                c[key] = entry[key].clone();
            }
            c
        })
        .collect()
}
pub(super) fn conversation_details(c: &Value) -> String {
    let date = c["lastMessageAt"]
        .as_str()
        .or(c["date"].as_str())
        .map(presentation::when)
        .unwrap_or_else(|| "date non disponible".into());
    let mut details = format!(
        "{} · {date}",
        c["projectName"].as_str().unwrap_or("Sans projet")
    );
    if let Some(state) = c["taskState"].as_str() {
        details.push_str(&format!(" · {}", presentation::state(state)));
    }
    if let Some(preview) = c["matchSnippet"]
        .as_str()
        .or(c["lastMessagePreview"].as_str())
        .filter(|p| !p.is_empty())
    {
        details.push_str(&format!(
            "\n{}",
            presentation::compact(
                &presentation::topic(preview)
                    .replace("**", "")
                    .replace('`', ""),
                80
            )
        ));
    }
    details
}
fn conversations(
    s: &mut Session,
    p: &Pair,
    rows: &mut Vec<Vec<Value>>,
    values: Vec<Value>,
    offset: usize,
    page: &str,
) -> String {
    let total = values.len();
    let mut text = presentation::heading(page);
    if total == 0 {
        text.push_str("\n\nAucune conversation à afficher.");
        return text;
    }
    text.push_str(&format!(
        "\n\n{}–{} sur {total}",
        offset + 1,
        (offset + 5).min(total)
    ));
    for (i, c) in values.into_iter().enumerate().skip(offset).take(5) {
        let Some(id) = c["id"].as_str() else { continue };
        let title = presentation::conversation_title(&c);
        let selected = s.composer.conversation.as_deref() == Some(id);
        let unread = s.preferences.unread.get(id).copied().unwrap_or(0);
        text.push_str(&format!(
            "\n\n**{}. {}**{}\n{}",
            i + 1,
            presentation::compact(&title, 72),
            if unread > 0 {
                format!(" · {unread} non lu(s)")
            } else {
                String::new()
            },
            conversation_details(&c)
        ));
        rows.push(vec![s.button(
            p,
            &format!(
                "{}{} · {}",
                if selected { "✓ " } else { "" },
                i + 1,
                presentation::compact(&title, 45)
            ),
            Action::SelectChat(id.into()),
        )]);
    }
    let mut arrows = vec![];
    if offset > 0 {
        arrows.push(s.button(
            p,
            "‹ Plus récentes",
            Action::Menu(format!("{page}@{}", offset.saturating_sub(5))),
        ));
    }
    if offset + 5 < total {
        arrows.push(s.button(
            p,
            "Plus anciennes ›",
            Action::Menu(format!("{page}@{}", offset + 5)),
        ));
    }
    if !arrows.is_empty() {
        rows.push(arrows);
    }
    text
}

fn list(
    s: &mut Session,
    p: &Pair,
    rows: &mut Vec<Vec<Value>>,
    values: Vec<Value>,
    offset: usize,
    page: &str,
    action: impl Fn(&Value) -> Option<Action>,
) {
    let total = values.len();
    for (index, value) in values.into_iter().enumerate().skip(offset).take(10) {
        if let Some(a) = action(&value) {
            let name = presentation::item(page, &value, index);
            rows.push(vec![s.button(p, &name, a)]);
        }
    }
    arrows(s, p, rows, total, offset, page);
}
fn arrows(
    s: &mut Session,
    p: &Pair,
    rows: &mut Vec<Vec<Value>>,
    total: usize,
    offset: usize,
    page: &str,
) {
    let mut arrows = vec![];
    if offset > 0 {
        arrows.push(s.button(
            p,
            "← Précédent",
            Action::Menu(format!("{page}@{}", offset.saturating_sub(10))),
        ));
    }
    if offset + 10 < total {
        arrows.push(s.button(
            p,
            "Suivant →",
            Action::Menu(format!("{page}@{}", offset + 10)),
        ));
    }
    if !arrows.is_empty() {
        rows.push(arrows);
    }
}
fn artifact_next(s: &mut Session, p: &Pair, rows: &mut Vec<Vec<Value>>, data: &Value, query: &str) {
    if let Some(cursor) = data["nextCursor"].as_str() {
        let mut pairs = url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .filter(|(k, _)| k != "cursor")
            .collect::<Vec<_>>();
        pairs.push(("cursor".into(), cursor.into()));
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish();
        rows.push(row(
            s,
            p,
            "Plus anciens",
            Action::Menu(format!("fichiers-suite?{}", enc(&query))),
        ));
    }
}
pub(super) fn mutation_summary(method: &str, path: &str, body: &Value) -> String {
    let action = if path.starts_with("/approvals/") {
        match body["decision"].as_str() {
            Some("approved") => "Autoriser",
            Some("denied") => "Refuser",
            _ => "Répondre à la demande",
        }
    } else if method == "LOCAL" && path == "notifications" {
        if body["enabled"] == true {
            "Recevoir toutes les futures notifs Telegram"
        } else {
            "Limiter les notifs aux conversations ouvertes"
        }
    } else if method == "LOCAL" && path == "permission" {
        if body["enabled"] == true {
            "Activer cette permission"
        } else {
            "Désactiver cette permission"
        }
    } else if method == "POST" && path == "/projects" {
        "Créer le projet"
    } else if path.ends_with("/cancel") {
        "Arrêter ce travail"
    } else if path.ends_with("/retry") {
        "Relancer ce travail"
    } else if path.ends_with("/resend") {
        "Modifier et renvoyer le message"
    } else if path.ends_with("/run") {
        "Exécuter maintenant"
    } else {
        match method {
            "DELETE" => "Supprimer l’élément sélectionné",
            "PATCH" => "Enregistrer les modifications",
            "POST" => "Enregistrer cette action",
            _ => "Appliquer ce choix",
        }
    };
    let mut text = format!("**Vérifiez avant de confirmer**\n{action}");
    if let Some(fields) = body.as_object() {
        for (key, value) in fields {
            let label = match key.as_str() {
                "name" => "Nom",
                "title" => "Titre",
                "localPath" => "Dossier sur le Mac",
                "objective" => "Objectif",
                "description" => "Description",
                "instructions" | "customInstructions" => "Instructions",
                "prompt" => "Message",
                "decision" => continue,
                "permissionDuration" => "Durée",
                "id" => "Permission",
                "enabled" => "Activé",
                "mode" | "bobMode" | "defaultMode" => "Mode",
                "language" => "Langue",
                "color" => "Couleur",
                "memoryEnabled" => "Mémoire",
                "runAt" => "Heure",
                "timezone" => "Fuseau horaire",
                "frequency" => "Fréquence",
                "pluginIds" => "Plugins",
                "skillSlugs" => "Skills",
                "integrationIds" => "Intégrations",
                "projectId" => "Projet",
                "pinned" => "Épinglé",
                "archived" => "Archivé",
                "sandboxMode" => "Isolation",
                "model" | "icaModel" => "Modèle",
                "reasoningEffort" | "icaReasoningEffort" => "Raisonnement",
                _ => "Option",
            };
            let display = match value {
                Value::Null => continue,
                Value::Bool(value) => if *value { "Oui" } else { "Non" }.into(),
                Value::String(value) if key == "permissionDuration" => match value.as_str() {
                    "once" => "Une seule fois",
                    "task" => "Pour cette tâche",
                    "always" => "Toujours",
                    _ => value,
                }
                .into(),
                Value::String(value) => value.clone(),
                Value::Array(values) if values.is_empty() => continue,
                Value::Array(values) => values
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                Value::Number(value) => value.to_string(),
                Value::Object(_) => "Choix détaillé dans l’étape précédente".into(),
            };
            text.push_str(&format!("\n**{label}** : {display}"));
        }
    }
    text
}
fn check_mutation(method: &str, path: &str, body: &Value) -> String {
    mutation_summary(method, path, body)
}
pub(super) fn return_action(path: &str, body: &Value) -> Action {
    let parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
    let family = parts.first().copied().unwrap_or("");
    if let Some(raw) = parts.get(1) {
        let id = url::form_urlencoded::parse(format!("id={raw}").as_bytes())
            .next()
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default();
        let kind = match family {
            "conversations" => "chat",
            "projects" => "project",
            "schedules" => "schedule",
            "plugins" => "plugins",
            "skills" => "skills",
            "integrations" => "integrations",
            "artifacts" => "artifact",
            _ => "",
        };
        if !kind.is_empty() {
            return Action::View(
                if kind == "skills" {
                    format!("skills@{}", body["scope"].as_str().unwrap_or(""))
                } else {
                    kind.into()
                },
                id,
            );
        }
    }
    Action::Menu(
        match family {
            "projects" => "projets",
            "conversations" | "recherche" => "conversations",
            "schedules" => "planifie",
            "approvals" => "accords",
            "artifacts" | "fichiers-recherche" => "fichiers",
            "notifications" | "settings" => "reglages",
            _ => "composeur",
        }
        .into(),
    )
}
pub(super) fn after_action(method: &str, path: &str, body: &Value) -> Action {
    if method == "DELETE" {
        return Action::Menu(
            match path.split('/').nth(1).unwrap_or("") {
                "conversations" => "conversations",
                "projects" => "projets",
                "schedules" => "planifie",
                "artifacts" => "fichiers",
                _ => "reglages",
            }
            .into(),
        );
    }
    return_action(path, body)
}
pub(super) fn action_caption(action: &Action) -> String {
    let name = match action {
        Action::Menu(page) => presentation::title(page),
        Action::View(kind, _) => match kind.as_str() {
            "chat" => "Conversation",
            "project" => "Projet",
            "schedule" => "Planification",
            _ => "Détails",
        },
        _ => "Accueil",
    };
    format!("‹ {name}")
}
pub(super) async fn confirmation_text(
    local: &LocalApi,
    method: &str,
    path: &str,
    body: &Value,
) -> String {
    let mut text = mutation_summary(method, path, body);
    let parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
    let id = parts.get(1).copied().unwrap_or("");
    let target = match parts.first().copied().unwrap_or("") {
        "conversations" => local.get("/conversations").await.ok().and_then(|data| {
            conversation_values(&data)
                .into_iter()
                .find(|c| c["id"] == id)
                .map(|c| presentation::conversation_title(&c))
        }),
        "projects" | "schedules" => {
            let family = parts[0];
            local
                .get(&format!("/{family}"))
                .await
                .ok()
                .and_then(|data| {
                    items(&data, family)
                        .into_iter()
                        .find(|v| v["id"] == id)
                        .map(|v| label(&v).to_owned())
                })
        }
        "tasks" => local
            .get(&format!("/tasks/{id}"))
            .await
            .ok()
            .map(|v| presentation::topic(label(&v["task"]))),
        "artifacts" => local
            .get(&format!("/artifacts/{id}"))
            .await
            .ok()
            .map(|v| label(&v).to_owned()),
        _ => None,
    };
    if let Some(target) = target {
        text.push_str(&format!(
            "\n\nConcerne : **{}**",
            presentation::compact(&target, 100)
        ));
    }
    text
}
fn confirm_rows(
    s: &mut Session,
    p: &Pair,
    method: String,
    path: String,
    body: Value,
) -> Vec<Vec<Value>> {
    let cancel = return_action(&path, &body);
    vec![
        row(s, p, "Confirmer", Action::Execute(method, path, body)),
        row(s, p, "Annuler", cancel),
    ]
}

pub(super) async fn ask(api: &TelegramApi, p: &Pair, s: &mut Session) -> AppResult<()> {
    let f = s.pending.clone().ok_or_else(auth::invalid)?;
    if f.index >= f.fields.len() {
        let text =
            controls::confirmation(&s.language, &check_mutation(&f.method, &f.path, &f.body));
        s.pending = None;
        let rows = confirm_rows(s, p, f.method, f.path, f.body);
        return api.say(p.chat, &text, keyboard(rows)).await;
    }
    let field = &f.fields[f.index];
    let mut rows = vec![];
    if let InputKind::Choices(values) = &field.kind {
        for (name, value) in values.iter().skip(f.choice_offset).take(10) {
            rows.push(row(
                s,
                p,
                &controls::text(&s.language, name),
                Action::Input(f.id.clone(), f.index, value.clone()),
            ));
        }
    }
    if let InputKind::Multiple(values) = &field.kind {
        let selected = f.body[&field.key].as_array().cloned().unwrap_or_default();
        for (name, value) in values.iter().skip(f.choice_offset).take(10) {
            rows.push(row(
                s,
                p,
                &format!(
                    "{} {}",
                    if selected.contains(value) {
                        "✓"
                    } else {
                        "○"
                    },
                    name
                ),
                Action::Input(f.id.clone(), f.index, json!({"toggle":value})),
            ));
        }
        rows.push(row(
            s,
            p,
            "Terminé",
            Action::Input(f.id.clone(), f.index, json!({"done":true})),
        ));
    }
    if let InputKind::Choices(values) | InputKind::Multiple(values) = &field.kind {
        let mut arrows = vec![];
        if f.choice_offset > 0 {
            arrows.push(s.button(
                p,
                "← Précédent",
                Action::Input(
                    f.id.clone(),
                    f.index,
                    json!({"page":f.choice_offset.saturating_sub(10)}),
                ),
            ));
        }
        if f.choice_offset + 10 < values.len() {
            arrows.push(s.button(
                p,
                "Suivant →",
                Action::Input(f.id.clone(), f.index, json!({"page":f.choice_offset+10})),
            ));
        }
        if !arrows.is_empty() {
            rows.push(arrows);
        }
    }
    if field.optional {
        rows.push(row(
            s,
            p,
            "Conserver / passer",
            Action::Input(f.id.clone(), f.index, Value::Null),
        ));
    }
    rows.push(row(
        s,
        p,
        "Annuler et revenir",
        return_action(&f.path, &f.body),
    ));
    api.say(
        p.chat,
        &format!(
            "**{}**\n{} {}/{} — {}\n{}",
            controls::text(&s.language, &f.title),
            controls::text(&s.language, "Étape"),
            f.index + 1,
            f.fields.len(),
            controls::text(&s.language, &field.label),
            controls::text(&s.language, "Répondez ici, ou utilisez /cancel.")
        ),
        keyboard(rows),
    )
    .await
}
pub(super) async fn accept(
    api: &TelegramApi,
    local: &LocalApi,
    p: &Pair,
    s: &mut Session,
    expected: Option<(String, usize)>,
    value: Value,
) -> AppResult<()> {
    let f = s.pending.as_mut().ok_or_else(auth::invalid)?;
    if expected
        .as_ref()
        .is_some_and(|(id, index)| id != &f.id || *index != f.index)
    {
        return Err(auth::invalid());
    }
    let field = f.fields.get(f.index).cloned().ok_or_else(auth::invalid)?;
    if let Some(page) = value["page"].as_u64() {
        let count = match &field.kind {
            InputKind::Choices(v) | InputKind::Multiple(v) => v.len(),
            _ => 0,
        };
        if expected.is_none() || page as usize >= count {
            return Err(auth::invalid());
        }
        f.choice_offset = page as usize;
        return ask(api, p, s).await;
    }
    let value = match &field.kind {
        InputKind::Choices(values)
            if !(field.optional && value.is_null()) && !values.iter().any(|(_, v)| v == &value) =>
        {
            return Err(AppError::ValidationFailed(
                "Choisissez un bouton de cette étape.".into(),
            ))
        }
        InputKind::Multiple(values) => {
            if value["done"] == true {
                f.choice_offset = 0;
                f.index += 1;
                return ask(api, p, s).await;
            }
            let chosen = &value["toggle"];
            if !values.iter().any(|(_, v)| v == chosen) {
                return Err(auth::invalid());
            }
            let mut set = f.body[&field.key].as_array().cloned().unwrap_or_default();
            if set.contains(chosen) {
                set.retain(|v| v != chosen);
            } else {
                set.push(chosen.clone());
            }
            f.body[&field.key] = json!(set);
            return ask(api, p, s).await;
        }
        _ => value,
    };
    if !value.is_null() {
        if let Some(text) = value.as_str() {
            if text.trim().is_empty() || text.len() > 64 * 1024 {
                return Err(AppError::ValidationFailed(
                    "Valeur vide ou trop longue.".into(),
                ));
            }
        }
        f.body[&field.key] = value;
        if field.key == "prompt" {
            if let Some(prefix) = f
                .body
                .as_object_mut()
                .and_then(|body| body.remove("_telegramMentions"))
            {
                let mentions = prefix
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                if !mentions.is_empty() {
                    f.body["prompt"] = json!(format!(
                        "{}\n\n{}",
                        mentions,
                        f.body["prompt"].as_str().unwrap_or("")
                    ));
                }
            }
        }
    }
    f.index += 1;
    f.choice_offset = 0;
    if f.index >= f.fields.len() && f.method == "SEARCH" {
        let q = f.body["q"].as_str().unwrap_or("").to_owned();
        let path = f.path.clone();
        s.pending = None;
        let (text, rows) = page(local, p, s, &format!("{path}?{}", enc(&q))).await?;
        return api.say(p.chat, &text, keyboard(rows)).await;
    }
    ask(api, p, s).await
}
fn schedule_fields() -> Vec<Field> {
    vec![
        text("name", "Nom"),
        text("instructions", "Travail à effectuer"),
        choices(
            "cronOrEvent",
            "Fréquence",
            vec![
                ("Chaque jour".into(), json!("daily")),
                ("Chaque semaine".into(), json!("weekly")),
                ("Chaque mois".into(), json!("monthly")),
                ("Toutes les heures".into(), json!("hourly")),
            ],
        ),
        optional("runAt", "Heure HH:MM, par exemple 09:00, ou passer"),
        text("timezone", "Fuseau, par exemple Europe/Paris"),
    ]
}
fn project_fields() -> Vec<Field> {
    vec![
        text("name", "Nom du projet"),
        optional("localPath", "Dossier sur le Mac, ou passer"),
        optional("objective", "Objectif, ou passer"),
    ]
}
fn record<'a>(values: &'a [Value], id: &str) -> AppResult<&'a Value> {
    values
        .iter()
        .find(|v| v["id"] == id)
        .ok_or_else(auth::invalid)
}

pub(super) async fn page(
    local: &LocalApi,
    p: &Pair,
    s: &mut Session,
    full_page: &str,
) -> AppResult<(String, Vec<Vec<Value>>)> {
    let (base, offset) = full_page
        .rsplit_once('@')
        .and_then(|(a, b)| b.parse::<usize>().ok().map(|n| (a, n)))
        .unwrap_or((full_page, 0));
    let mut rows = vec![];
    let mut heading = presentation::heading(base);
    match base {
        "accueil" => {
            let conversation = if let Some(cid) = s.composer.conversation.as_deref() {
                conversation_values(&local.get("/conversations").await?)
                    .into_iter()
                    .find(|c| c["id"] == cid)
                    .map(|c| presentation::conversation_title(&c))
                    .unwrap_or_else(|| "Aucune conversation sélectionnée".into())
            } else {
                "Aucune conversation sélectionnée".into()
            };
            let bootstrap = local.get("/bootstrap").await?;
            let model = s
                .composer
                .model
                .as_deref()
                .or_else(|| bootstrap["ica"]["defaultModel"].as_str())
                .filter(|value| !value.is_empty())
                .unwrap_or("modèle configuré");
            heading=format!("**Bob Work**\n{}\n{} · {}\n\nÉcrivez ici pour parler à Bob. Accueil = navigation. Dot / Bot (suggestions) reste sur macOS.",conversation,presentation::mode(&s.composer.mode),model);
            rows.push(row(s, p, "＋ Nouveau chat", Action::NewChat));
            for pair in [
                [
                    ("💬 Conversations", "conversations"),
                    ("📁 Projets", "projets"),
                ],
                [
                    ("⚡ Activité", "taches"),
                    ("✅ À approuver", "accords"),
                ],
                [
                    ("📎 Fichiers", "fichiers"),
                    ("⏰ Planning", "planifie"),
                ],
                [
                    ("🎛 Harnais", "composeur"),
                    ("⚙️ Réglages", "reglages"),
                ],
            ] {
                rows.push(
                    pair.into_iter()
                        .map(|(label, page)| s.button(p, label, Action::Menu(page.into())))
                        .collect(),
                );
            }
            rows.push(row(
                s,
                p,
                "📊 Statut Bob Work",
                Action::WidgetStatus,
            ));
            rows.push(
                [
                    ("✅ Accords (widget)", Action::WidgetApprovals),
                    ("⚡ Travaux (widget)", Action::WidgetActivity),
                ]
                .into_iter()
                .map(|(label, action)| s.button(p, label, action))
                .collect(),
            );
            if !s.queue.is_empty() {
                rows.push(row(
                    s,
                    p,
                    &format!("📥 File ({})", s.queue.len()),
                    Action::Menu("file-attente".into()),
                ));
            }
            if !s.draft.is_empty() {
                rows.push(row(
                    s,
                    p,
                    &format!("📎 Pièces ({})", s.draft.len()),
                    Action::Menu("pieces-jointes".into()),
                ));
            }
        }

        "conversations" | "archives" => {
            let archived = base == "archives";
            let data = local
                .get(if archived {
                    "/conversations?archived=true"
                } else {
                    "/conversations"
                })
                .await?;
            if !archived {
                rows.push(row(s, p, "＋ Nouveau chat", Action::NewChat));
                rows.push(row(
                    s,
                    p,
                    "🔎 Rechercher",
                    form(
                        "Recherche",
                        "SEARCH",
                        "recherche",
                        json!({}),
                        vec![text("q", "Texte à rechercher")],
                    ),
                ));
                let search = rows.pop().unwrap_or_default();
                if let Some(first) = rows.last_mut() {
                    first.extend(search);
                }
            }
            heading = conversations(s, p, &mut rows, conversation_values(&data), offset, base);
        }

        "projets" => {
            rows.push(row(
                s,
                p,
                "Sans projet",
                Action::SelectProject(None),
            ));
            rows.push(row(
                s,
                p,
                "＋ Nouveau projet",
                form(
                    "Nouveau projet",
                    "POST",
                    "/projects",
                    json!({"pluginIds":[],"skillSlugs":[],"integrationIds":[]}),
                    project_fields(),
                ),
            ));
            let data = local.get("/projects").await?;
            list(
                s,
                p,
                &mut rows,
                items(&data, "projects"),
                offset,
                base,
                |v| {
                    v["id"]
                        .as_str()
                        .map(|id| Action::View("project".into(), id.into()))
                },
            );
        }
        _ if base.starts_with("projet-conversations?")
            || base.starts_with("projet-taches?")
            || base.starts_with("projet-fichiers?") =>
        {
            let (family, id) = base.split_once('?').unwrap();
            let (path, key) = match family {
                "projet-conversations" => (
                    format!("/conversations?projectId={}", enc(id)),
                    "conversations",
                ),
                "projet-taches" => (format!("/tasks?projectId={}", enc(id)), "tasks"),
                _ => (
                    format!("/artifacts?projectId={}&limit=500", enc(id)),
                    "artifacts",
                ),
            };
            let data = local.get(&path).await?;
            if key == "conversations" {
                heading = conversations(s, p, &mut rows, conversation_values(&data), offset, base);
                page_nav(s, p, &mut rows, base);
                return Ok((heading, rows));
            }
            let values = items(&data, key)
                .into_iter()
                .map(|v| {
                    if key == "conversations" {
                        v["conversation"].clone()
                    } else {
                        v
                    }
                })
                .collect();
            list(s, p, &mut rows, values, offset, base, |v| {
                v["id"].as_str().map(|id| {
                    if key == "tasks" {
                        Action::Task(id.into())
                    } else {
                        Action::View(
                            if key == "conversations" {
                                "chat"
                            } else {
                                "artifact"
                            }
                            .into(),
                            id.into(),
                        )
                    }
                })
            });
            if key == "artifacts" {
                artifact_next(
                    s,
                    p,
                    &mut rows,
                    &data,
                    &format!("projectId={}&limit=500", enc(id)),
                );
            }
        }
        _ if base == "taches" || base.starts_with("taches~") => {
            let data = local.get("/tasks").await?;
            let filter = base.split_once('~').map(|(_, v)| v).unwrap_or("active");
            for (name, key) in [
                ("En cours", "active"),
                ("Terminés", "done"),
                ("Tous", "all"),
            ] {
                rows.push(row(
                    s,
                    p,
                    &format!("{}{}", if key == filter { "✓ " } else { "" }, name),
                    Action::Menu(format!("taches~{key}")),
                ));
            }
            let values = items(&data, "tasks")
                .into_iter()
                .filter(|v| {
                    let done = matches!(
                        v["state"].as_str(),
                        Some("completed" | "failed" | "cancelled")
                    );
                    filter == "all" || if filter == "done" { done } else { !done }
                })
                .collect::<Vec<_>>();
            heading = format!(
                "**{}**\n{}",
                match filter {
                    "done" => "Terminés",
                    "all" => "Tous",
                    _ => "En cours",
                },
                if values.is_empty() {
                    "Aucun élément dans ce filtre."
                } else {
                    "Touchez un élément pour le détail."
                }
            );
            list(s, p, &mut rows, values, offset, base, |v| {
                v["id"].as_str().map(|id| Action::Task(id.into()))
            });
        }
        "accords" => {
            let data = local.get("/approvals").await?;
            let mut values = items(&data, "approvals");
            for value in &mut values {
                value["title"] = value["humanDescription"].clone();
            }
            heading = if values.is_empty() {
                "**Rien à approuver**\nBob vous préviendra ici si besoin.".into()
            } else {
                format!("**{} à approuver**\nOuvrez une demande pour autoriser ou refuser.",values.len())
            };
            list(s, p, &mut rows, values, offset, base, |v| {
                Some(Action::Approval(v.clone()))
            });
        }
        "fichiers" => {
            rows.push(row(
                s,
                p,
                "🔎 Rechercher",
                form(
                    "Recherche de fichiers",
                    "SEARCH",
                    "fichiers-recherche",
                    json!({}),
                    vec![text("q", "Nom du fichier")],
                ),
            ));
            rows.push(row(
                s,
                p,
                "Par type",
                Action::Menu("fichiers-types".into()),
            ));
            let data = local.get("/artifacts?limit=500").await?;
            list(
                s,
                p,
                &mut rows,
                items(&data, "artifacts"),
                offset,
                base,
                |v| {
                    v["id"]
                        .as_str()
                        .map(|id| Action::View("artifact".into(), id.into()))
                },
            );
            artifact_next(s, p, &mut rows, &data, "limit=500");
        }
        "fichiers-types" => {
            heading = "**Type**\nQuel type cherchez-vous ?".into();
            for (name, category) in [
                ("Tous", "all"),
                ("Images", "images"),
                ("PDF", "pdf"),
                ("Word", "word"),
                ("Excel", "excel"),
                ("PowerPoint", "powerpoint"),
                ("Texte", "text"),
            ] {
                rows.push(row(
                    s,
                    p,
                    name,
                    Action::Menu(format!("fichiers-categorie?{category}")),
                ));
            }
        }
        "planifie" => {
            rows.push(row(s,p,"＋ Nouveau",form("Nouveau planning","POST","/schedules",json!({"timezone":"Europe/Paris","projectId":s.composer.project,"pluginOrMode":s.composer.mode,"offlineBehavior":"run_on_wake","overlapPolicy":"queue"}),schedule_fields())));
            let data = local.get("/schedules").await?;
            list(
                s,
                p,
                &mut rows,
                items(&data, "schedules"),
                offset,
                base,
                |v| {
                    v["id"]
                        .as_str()
                        .map(|id| Action::View("schedule".into(), id.into()))
                },
            );
        }
        "composeur" => {
            let bootstrap = local.get("/bootstrap").await?;
            let model = s
                .composer
                .model
                .as_deref()
                .or_else(|| bootstrap["ica"]["defaultModel"].as_str())
                .filter(|value| !value.is_empty())
                .unwrap_or("modèle configuré");
            heading = format!(
                "**Harnais**\nPour vos prochains messages.\nMode : {}\nModèle : {}\nRaisonnement : {}",
                presentation::mode(&s.composer.mode),
                model,
                presentation::reasoning(s.composer.reasoning.as_deref().or(bootstrap["ica"]["reasoningEffort"].as_str()).unwrap_or("medium"))
            );
            for (name, page) in [
                ("Modèle", "modeles"),
                ("Mode", "modes"),
                ("Outils", "capacites"),
                ("Raisonnement", "raisonnement"),
                ("Moteur", "fournisseurs"),
                ("File d’attente", "file-attente"),
                ("Pièces jointes", "pieces-jointes"),
                ("Commandes", "commandes"),
                ("Extensions", "extensions"),
            ] {
                rows.push(row(s, p, name, Action::Menu(page.into())));
            }
            rows.push(row(s, p, "Permissions", Action::Permissions));
        }
        "fournisseurs" => {
            let b = local.get("/bootstrap").await?;
            if b["bobAvailable"] == true {
                rows.push(row(s, p, "IBM Bob", Action::Provider("bob".into())));
            }
            for r in items(&b["ica"], "runtimes") {
                if let Some(kind) = r["kind"].as_str() {
                    rows.push(row(
                        s,
                        p,
                        match kind {
                            "ica" => "ICA",
                            "ollama" => "Ollama",
                            "custom" => "API custom",
                            _ => kind,
                        },
                        Action::Provider(kind.into()),
                    ));
                }
            }
            heading.push_str("\nMoteurs déjà configurés sur le Mac.");
        }
        "modes" => {
            let bootstrap = local.get("/bootstrap").await?;
            let data = if bootstrap["ica"]["agentProvider"] == "ica" {
                json!({"modes":[{"id":"auto","name":"Auto"},{"id":"ask","name":"Ask"},{"id":"plan","name":"Plan"},{"id":"orchestrator","name":"Orchestrator"}]})
            } else {
                local.get("/modes").await?
            };
            let values = items(&data, "modes")
                .into_iter()
                .map(|mut v| {
                    let id = v["id"].as_str().unwrap_or("");
                    v["title"] = json!(format!(
                        "{}{}",
                        if id == s.composer.mode { "✓ " } else { "" },
                        presentation::mode(id)
                    ));
                    v
                })
                .collect();
            list(s, p, &mut rows, values, offset, base, |v| {
                v["id"].as_str().map(|id| Action::SetMode(id.into()))
            });
        }
        _ if base == "modeles" || base.starts_with("modeles?") => {
            let b = local.get("/bootstrap").await?;
            let query = base.strip_prefix("modeles?").unwrap_or("");
            let query = url::form_urlencoded::parse(format!("q={query}").as_bytes())
                .next()
                .map(|(_, q)| q.into_owned().to_lowercase())
                .unwrap_or_default();
            let values = items(&b["ica"], "models")
                .into_iter()
                .map(|v| {
                    if let Some(id) = v.as_str() {
                        json!({"id":id,"name":id})
                    } else {
                        v
                    }
                })
                .filter(|v| {
                    query.is_empty()
                        || v["name"]
                            .as_str()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&query)
                })
                .collect();
            list(s, p, &mut rows, values, offset, base, |v| {
                v["id"].as_str().map(|id| Action::SetModel(id.into()))
            });
            rows.push(row(
                s,
                p,
                "Rechercher",
                form(
                    "Modèle",
                    "SEARCH",
                    "modeles",
                    json!({}),
                    vec![text("q", "Nom du modèle")],
                ),
            ));
        }
        "raisonnement" => {
            for (id, name) in [("low", "Faible"), ("medium", "Moyen"), ("high", "Élevé")] {
                rows.push(row(s, p, name, Action::SetReasoning(id.into())));
            }
        }
        "capacites" => {
            for (label, page) in [
                ("Plugins", "selection-plugins"),
                ("Skills", "selection-skills"),
                ("MCP", "selection-mcpServers"),
                ("Bases", "selection-dbConnections"),
                ("Intégrations", "selection-integrations"),
                ("Agents", "selection-capabilities"),
                ("API", "selection-apis"),
            ] {
                rows.push(row(s, p, label, Action::Menu(page.into())));
            }
        }
        "pieces-jointes" => {
            heading=format!("**Pièces jointes** · {}\nJoignez via Telegram, ou /joindre puis /send.",s.draft.len());
            if s.draft.is_empty() {
                heading="**Aucune pièce**\nTrombone Telegram, ou /joindre pour en préparer plusieurs.".into();
            }
            for (index, file) in s.draft.clone().iter().enumerate() {
                rows.push(row(
                    s,
                    p,
                    &format!(
                        "Retirer {}",
                        file["name"].as_str().unwrap_or("pièce jointe")
                    ),
                    Action::DraftRemove(index),
                ));
            }
        }
        "file-attente" => {
            heading=format!("**File d’attente** · {}\nOrdre et conversation conservés.",s.queue.len());
            if s.queue.is_empty() {
                heading="**File vide**\nLes messages attendent ici si Bob est déjà occupé.".into();
            }
            for (index, item) in s.queue.clone().iter().enumerate() {
                heading.push_str(&format!(
                    "\n{}. {}",
                    index + 1,
                    item.body["prompt"]
                        .as_str()
                        .unwrap_or("")
                        .chars()
                        .take(160)
                        .collect::<String>()
                ));
                if item.blocked {
                    rows.push(row(
                        s,
                        p,
                        &format!("Réessayer {}", index + 1),
                        Action::Confirm(
                            "LOCAL".into(),
                            "queue-retry".into(),
                            json!({"id":item.id}),
                        ),
                    ));
                }
                rows.push(vec![
                    s.button(
                        p,
                        &format!("{} ↑", index + 1),
                        Action::QueueMove(item.id.clone(), -1),
                    ),
                    s.button(
                        p,
                        &format!("{} ↓", index + 1),
                        Action::QueueMove(item.id.clone(), 1),
                    ),
                    s.button(
                        p,
                        &format!("Retirer {}", index + 1),
                        Action::QueueRemove(item.id.clone()),
                    ),
                ]);
            }
            if !s.queue.is_empty() {
                rows.push(row(s, p, "Vider la file", Action::QueueRemove("*".into())));
            }
        }
        "extensions" => {
            for (label, page) in [
                ("Plugins", "gestion-plugins"),
                ("Skills", "gestion-skills"),
                ("Intégrations", "gestion-integrations"),
            ] {
                rows.push(row(s, p, label, Action::Menu(page.into())));
            }
        }
        "commandes" => {
            let v = local.get("/slash-commands").await?;
            let values = items(&v, "commands")
                .into_iter()
                .map(|mut c| {
                    c["title"] = json!(format!(
                        "/{}",
                        c["name"]
                            .as_str()
                            .or(c["command"].as_str())
                            .unwrap_or("")
                            .trim_start_matches('/')
                    ));
                    c
                })
                .collect();
            list(s, p, &mut rows, values, offset, base, |v| {
                v["name"]
                    .as_str()
                    .or(v["command"].as_str())
                    .map(|name| Action::Command(name.trim_start_matches('/').into()))
            });
            heading.push_str("\nChoisissez, puis envoyez les infos.");
        }
        "reglages" => {
            let b = local.get("/bootstrap").await?;
            let usage = local.get("/usage").await.unwrap_or(Value::Null);
            let sync = local.get("/sync").await.unwrap_or(Value::Null);
            heading = parity::settings_summary(&b, &usage, &sync);
            rows.push(row(
                s,
                p,
                "Langue",
                Action::Menu("langue".into()),
            ));
            rows.push(row(
                s,
                p,
                if s.preferences.all_notifications {
                    "Notifs limitées"
                } else {
                    "Toutes les notifs"
                },
                Action::Confirm(
                    "LOCAL".into(),
                    "notifications".into(),
                    json!({"enabled":!s.preferences.all_notifications}),
                ),
            ));
            rows.push(row(
                s,
                p,
                "Archives",
                Action::Menu("archives".into()),
            ));
            rows.push(row(
                s,
                p,
                "Accès Mac",
                form(
                    "Accès Mac",
                    "PATCH",
                    "/settings/execution-mode",
                    json!({}),
                    vec![choices(
                        "sandboxMode",
                        "Où Bob peut travailler ?",
                        vec![
                            ("Dossier isolé".into(), json!(true)),
                            ("Accès Mac".into(), json!(false)),
                        ],
                    )],
                ),
            ));
            rows.push(row(
                s,
                p,
                "Effacer position",
                Action::Confirm("DELETE".into(), "/location".into(), Value::Null),
            ));
            heading.push_str(
                "\nPosition : partagez-la via Telegram.",
            );
        }
        "langue" => {
            heading = controls::text(&s.language, "Langue");
            for (language, title) in [("fr", "Français"), ("en", "Anglais"), ("es", "Espagnol")] {
                let label = if s.language == language {
                    format!("✓ {title}")
                } else {
                    title.into()
                };
                rows.push(row(s, p, &label, Action::Language(language.into())));
            }
        }
        _ if base.starts_with("journal?") || base.starts_with("executions?") => {
            let (family, id) = base.split_once('?').unwrap();
            let data = local
                .get(&if family == "journal" {
                    format!("/tasks/{}", enc(id))
                } else {
                    format!("/schedules/{}/runs", enc(id))
                })
                .await?;
            let values = items(
                &data,
                if family == "journal" {
                    "events"
                } else {
                    "runs"
                },
            );
            heading = if family == "journal" {
                "**Journal**"
            } else {
                "**Exécutions**"
            }
            .into();
            for entry in values.iter().skip(offset).take(10) {
                heading.push_str(&format!(
                    "\n\n{} · {}\n{}",
                    entry["createdAt"]
                        .as_str()
                        .or(entry["scheduledFor"].as_str())
                        .unwrap_or(""),
                    entry["title"]
                        .as_str()
                        .or(entry["state"].as_str())
                        .or(entry["type"].as_str())
                        .unwrap_or("Activité"),
                    entry["content"]
                        .as_str()
                        .or(entry["summary"].as_str())
                        .or(entry["error"].as_str())
                        .unwrap_or("")
                ));
                if family == "executions" {
                    if let Some(task) = entry["taskId"].as_str() {
                        rows.push(row(s, p, "Voir", Action::Task(task.into())));
                    }
                }
            }
            arrows(s, p, &mut rows, values.len(), offset, base);
        }
        _ if base.starts_with("fichiers-suite?") => {
            let encoded = base.strip_prefix("fichiers-suite?").unwrap();
            let query = url::form_urlencoded::parse(format!("q={encoded}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default();
            let data = local.get(&format!("/artifacts?{query}")).await?;
            list(
                s,
                p,
                &mut rows,
                items(&data, "artifacts"),
                offset,
                base,
                |v| {
                    v["id"]
                        .as_str()
                        .map(|id| Action::View("artifact".into(), id.into()))
                },
            );
            artifact_next(s, p, &mut rows, &data, &query);
        }
        _ if base.starts_with("selection-") || base.starts_with("gestion-") => {
            let (catalog_page, query) = base.split_once('?').unwrap_or((base, ""));
            let query = url::form_urlencoded::parse(format!("q={query}").as_bytes())
                .next()
                .map(|(_, value)| value.into_owned())
                .unwrap_or_default();
            let (kind, selection) = if let Some(kind) = catalog_page.strip_prefix("selection-") {
                (kind, true)
            } else {
                (catalog_page.strip_prefix("gestion-").unwrap(), false)
            };
            let (kind, filter) = kind.split_once('~').unwrap_or((kind, "all"));
            let data = local.get("/catalog").await?;
            let mut values = parity::catalog_values(&data, kind);
            let selected = match kind {
                "plugins" => s.composer.plugins.clone(),
                "skills" => s.composer.skills.clone(),
                "mcpServers" => s.composer.mcps.clone(),
                "dbConnections" => s.composer.dbs.clone(),
                _ => s.composer.mentions.clone(),
            };
            for value in &mut values {
                if selection {
                    value["id"] = parity::selection_key(kind, value)
                        .map(Value::String)
                        .unwrap_or(Value::Null);
                } else if value["id"].is_null() {
                    value["id"] = value["slug"]
                        .as_str()
                        .or(value["name"].as_str())
                        .map(|s| json!(s))
                        .unwrap_or(Value::Null);
                }
            }
            let selected_names = selected
                .iter()
                .filter_map(|id| {
                    values
                        .iter()
                        .find(|v| v["id"] == *id)
                        .map(presentation::resource_name)
                })
                .collect::<Vec<_>>()
                .join(", ");
            values.retain(|v| {
                (!selection || parity::selectable(kind, v))
                    && match filter {
                        "favorites" => v["favorite"] == true,
                        "recent" => v["lastUsedAt"].is_string(),
                        "ica" => v["runtime"] == "ica" || v["scope"] == "global-ica",
                        "builtin" => v["builtin"] == true && v["runtime"] != "ica",
                        "personal" => v["builtin"] != true && v["runtime"] != "ica",
                        _ => true,
                    }
                    && (query.is_empty()
                        || ["name", "slug", "description", "kind"].iter().any(|key| {
                            v[*key]
                                .as_str()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&query.to_lowercase())
                        }))
            });
            let title = match kind {
                "plugins" => "Plugins",
                "skills" => "Skills",
                "mcpServers" => "MCP",
                "dbConnections" => "Bases",
                "integrations" => "Intégrations",
                "capabilities" => "Agents",
                "apis" => "API",
                _ => "Extensions",
            };
            heading = format!(
                "**{title}** · {} résultat(s)\nSélection : {}",
                values.len(),
                if selected_names.is_empty() {
                    "aucune"
                } else {
                    &selected_names
                }
            );
            if selection {
                heading.push_str("\nCochez, puis revenez au chat.");
            } else {
                heading=format!("**{title}** · {} résultat(s)\nÉtat et favoris. Ouvrez une fiche pour modifier.",values.len());
            }
            for value in &mut values {
                if selection
                    && value["id"]
                        .as_str()
                        .is_some_and(|id| selected.iter().any(|v| v == id))
                {
                    value["title"] = json!(format!("✓ {}", label(value)));
                }
            }
            list(s, p, &mut rows, values, offset, base, |v| {
                v["id"].as_str().map(|id| {
                    if selection {
                        Action::Toggle(
                            kind.into(),
                            id.into(),
                            presentation::resource_name(v),
                            full_page.into(),
                        )
                    } else {
                        Action::View(
                            if kind == "skills" {
                                format!("skills@{}", v["scope"].as_str().unwrap_or(""))
                            } else {
                                kind.into()
                            },
                            id.into(),
                        )
                    }
                })
            });
            if !selection {
                for (label, filter) in [
                    ("Tous", "all"),
                    ("Favoris", "favorites"),
                    ("Récents", "recent"),
                    ("Intégrés", "builtin"),
                    ("Personnels", "personal"),
                    ("ICA", "ica"),
                ] {
                    rows.push(row(
                        s,
                        p,
                        label,
                        Action::Menu(format!("gestion-{kind}~{filter}")),
                    ));
                }
            }
            rows.push(row(
                s,
                p,
                "Rechercher",
                form(
                    title,
                    "SEARCH",
                    catalog_page,
                    json!({}),
                    vec![text("q", "Nom ou mot-clé à rechercher")],
                ),
            ));
            if !query.is_empty() {
                rows.push(row(
                    s,
                    p,
                    "Tout afficher",
                    Action::Menu(catalog_page.into()),
                ));
            }
        }

        _ if base.starts_with("recherche?") => {
            let q = base.strip_prefix("recherche?").unwrap();
            let data = local.get(&format!("/search?q={q}&limit=60")).await?;
            heading = conversations(s, p, &mut rows, conversation_values(&data), offset, base);
        }

        _ if base.starts_with("fichiers-categorie?") || base.starts_with("fichiers-recherche?") => {
            let (key, value) = if let Some(v) = base.strip_prefix("fichiers-categorie?") {
                ("category", v)
            } else {
                ("q", base.strip_prefix("fichiers-recherche?").unwrap())
            };
            let decoded = url::form_urlencoded::parse(format!("q={value}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default();
            heading = if key == "q" {
                format!("**Recherche de fichiers**\n« {decoded} »")
            } else {
                format!(
                    "**Fichiers · {}**",
                    match decoded.as_str() {
                        "images" => "Images",
                        "pdf" => "PDF",
                        "word" => "Word",
                        "excel" => "Excel",
                        "powerpoint" => "PowerPoint",
                        "text" => "Texte",
                        _ => "Tous les types",
                    }
                )
            };
            let data = local
                .get(&format!("/artifacts?limit=500&{key}={value}"))
                .await?;
            list(
                s,
                p,
                &mut rows,
                items(&data, "artifacts"),
                offset,
                base,
                |v| {
                    v["id"]
                        .as_str()
                        .map(|id| Action::View("artifact".into(), id.into()))
                },
            );
            artifact_next(s, p, &mut rows, &data, &format!("limit=500&{key}={value}"));
        }
        _ => return Err(AppError::ValidationFailed("Menu inconnu.".into())),
    }
    if base != "accueil" {
        page_nav(s, p, &mut rows, base);
    }
    Ok((heading, rows))
}

pub(super) async fn view(
    local: &LocalApi,
    p: &Pair,
    s: &mut Session,
    kind: &str,
    id: &str,
) -> AppResult<(String, Vec<Vec<Value>>)> {
    let (kind, scope) = kind.split_once('@').unwrap_or((kind, ""));
    let mut rows = vec![];
    let mut heading;
    match kind {
        "chat" | "chat-settings" => {
            let data = local.get("/conversations").await?;
            let mut values = items(&data, "conversations");
            values.extend(items(
                &local.get("/conversations?archived=true").await?,
                "conversations",
            ));
            let entries = json!({"conversations":values});
            let normalized = conversation_values(&entries);
            let c = normalized
                .iter()
                .find(|v| v["id"] == id)
                .ok_or_else(auth::invalid)?;
            let path = format!("/conversations/{}", enc(id));
            heading = format!(
                "**{}**\n{}",
                presentation::conversation_title(c),
                conversation_details(c)
            );
            if c["archived"] != true {
                rows.push(row(
                    s,
                    p,
                    "Ouvrir",
                    Action::SelectChat(id.into()),
                ));
                rows.push(row(
                    s,
                    p,
                    "Messages",
                    Action::History(id.into(), None),
                ));
                if kind == "chat" {
                    rows.push(row(
                        s,
                        p,
                        "Gérer",
                        Action::View("chat-settings".into(), id.into()),
                    ));
                    back(
                        s,
                        p,
                        &mut rows,
                        "Conversations",
                        Action::Menu("conversations".into()),
                    );
                    return Ok((heading, rows));
                }
                rows.clear();
                rows.push(row(
                    s,
                    p,
                    "Renommer",
                    form(
                        "Renommer la conversation",
                        "PATCH",
                        &path,
                        json!({}),
                        vec![text("title", "Nouveau titre")],
                    ),
                ));
                rows.push(row(
                    s,
                    p,
                    if c["pinned"] == true {
                        "Désépingler"
                    } else {
                        "Épingler"
                    },
                    Action::Confirm(
                        "PATCH".into(),
                        path.clone(),
                        json!({"pinned":c["pinned"]!=true}),
                    ),
                ));
                let projects = items(&local.get("/projects").await?, "projects");
                let values = projects
                    .into_iter()
                    .filter_map(|v| Some((label(&v).to_owned(), v["id"].clone())))
                    .chain(std::iter::once(("Sans projet".into(), json!(""))))
                    .collect();
                rows.push(row(
                    s,
                    p,
                    "Déplacer",
                    form(
                        "Déplacer",
                        "PATCH",
                        &path,
                        json!({}),
                        vec![choices("projectId", "Projet", values)],
                    ),
                ));
            }
            rows.push(row(
                s,
                p,
                if c["archived"] == true {
                    "Désarchiver"
                } else {
                    "Archiver"
                },
                Action::Confirm(
                    "PATCH".into(),
                    path.clone(),
                    json!({"archived":c["archived"]!=true}),
                ),
            ));
            rows.push(row(
                s,
                p,
                "Supprimer",
                Action::Confirm("DELETE".into(), path, Value::Null),
            ));
        }
        "project" | "project-settings" => {
            let data = items(&local.get("/projects").await?, "projects");
            let v = record(&data, id)?;
            let path = format!("/projects/{}", enc(id));
            heading = format!(
                "**{}**\n{}\nDossier : {}\n{}",
                label(v),
                v["objective"].as_str().unwrap_or(""),
                v["localPath"].as_str().unwrap_or("—"),
                v["description"].as_str().unwrap_or("")
            );
            heading.push_str(&format!(
                "\nLangue : {} · Mémoire : {}\nMode : {}\nInstructions : {}",
                match v["language"].as_str().unwrap_or("auto") {
                    "fr" => "Français",
                    "en" => "Anglais",
                    "es" => "Espagnol",
                    _ => "Automatique",
                },
                if v["memoryEnabled"] == true {
                    "Activée"
                } else {
                    "Désactivée"
                },
                presentation::mode(v["defaultMode"].as_str().unwrap_or("agent")),
                v["customInstructions"].as_str().unwrap_or("—")
            ));
            rows.push(row(
                s,
                p,
                "Utiliser",
                Action::SelectProject(Some(id.into())),
            ));
            for (title, page) in [
                ("Conversations", "projet-conversations"),
                ("Activité", "projet-taches"),
                ("Fichiers", "projet-fichiers"),
            ] {
                rows.push(row(s, p, title, Action::Menu(format!("{page}?{id}"))));
            }
            if kind == "project" {
                rows.push(row(
                    s,
                    p,
                    "Modifier",
                    Action::View("project-settings".into(), id.into()),
                ));
                back(s, p, &mut rows, "Projets", Action::Menu("projets".into()));
                return Ok((heading, rows));
            }
            rows.clear();
            for (key, name) in [
                ("name", "Nom"),
                ("objective", "Objectif"),
                ("description", "Description"),
                ("customInstructions", "Instructions"),
                ("color", "Couleur"),
            ] {
                rows.push(row(
                    s,
                    p,
                    name,
                    form(
                        &format!("Projet — {name}"),
                        "PATCH",
                        &path,
                        json!({}),
                        vec![text(key, name)],
                    ),
                ));
            }
            rows.push(row(
                s,
                p,
                "Mémoire",
                form(
                    "Mémoire",
                    "PATCH",
                    &path,
                    json!({}),
                    vec![boolean("memoryEnabled", "Activer la mémoire ?")],
                ),
            ));
            rows.push(row(
                s,
                p,
                "Langue",
                form(
                    "Langue",
                    "PATCH",
                    &path,
                    json!({}),
                    vec![choices(
                        "language",
                        "Langue",
                        vec![
                            ("Français".into(), json!("fr")),
                            ("Automatique".into(), json!("auto")),
                            ("English".into(), json!("en")),
                            ("Español".into(), json!("es")),
                        ],
                    )],
                ),
            ));
            let modes = items(&local.get("/modes").await?, "modes")
                .into_iter()
                .map(|v| (label(&v).to_owned(), v["id"].clone()))
                .collect();
            rows.push(row(
                s,
                p,
                "Mode",
                form(
                    "Mode",
                    "PATCH",
                    &path,
                    json!({}),
                    vec![choices("defaultMode", "Mode", modes)],
                ),
            ));
            let catalog = local.get("/catalog").await?;
            for (family, key, title) in [
                ("plugins", "pluginIds", "Plugins"),
                ("skills", "skillSlugs", "Skills"),
                ("integrations", "integrationIds", "Intégrations"),
            ] {
                let values = items(&catalog, family)
                    .into_iter()
                    .map(|v| {
                        (
                            label(&v).to_owned(),
                            if family == "skills" {
                                v["slug"].clone()
                            } else {
                                v["id"].clone()
                            },
                        )
                    })
                    .collect();
                let old = if family == "integrations" {
                    v["allowedIntegrations"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                } else {
                    v["allowedPlugins"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|x| {
                            let id = x.as_str()?;
                            if family == "skills" {
                                id.strip_prefix("skill:").map(|s| json!(s))
                            } else {
                                (!id.starts_with("skill:")).then_some(x)
                            }
                        })
                        .collect()
                };
                rows.push(row(
                    s,
                    p,
                    title,
                    form(
                        title,
                        "PATCH",
                        &path,
                        json!({key:old}),
                        vec![Field {
                            key: key.into(),
                            label: title.into(),
                            kind: InputKind::Multiple(values),
                            optional: false,
                        }],
                    ),
                ));
            }
            rows.push(row(
                s,
                p,
                "Supprimer",
                Action::Confirm("DELETE".into(), path, Value::Null),
            ));
        }
        "schedule" => {
            let data = items(&local.get("/schedules").await?, "schedules");
            let v = record(&data, id)?;
            let path = format!("/schedules/{}", enc(id));
            heading = format!(
                "**{}**\n{}\nFréquence : {} · {}\nÉtat : {}\nProchaine exécution : {}",
                label(v),
                v["instructions"].as_str().unwrap_or(""),
                v["cronOrEvent"],
                v["runAt"],
                v["state"],
                v["nextRun"]
            );
            rows.push(row(
                s,
                p,
                if v["state"] == "active" {
                    "Suspendre"
                } else {
                    "Reprendre"
                },
                Action::Confirm(
                    "PATCH".into(),
                    format!("{path}/state"),
                    json!({"state":if v["state"]=="active"{"paused"}else{"active"}}),
                ),
            ));
            rows.push(row(
                s,
                p,
                "Exécuter",
                Action::Confirm("POST".into(), format!("{path}/run"), Value::Null),
            ));
            rows.push(row(
                s,
                p,
                "Exécutions",
                Action::View("runs".into(), id.into()),
            ));
            for field in schedule_fields() {
                rows.push(row(
                    s,
                    p,
                    &field.label.clone(),
                    form(
                        "Modifier la planification",
                        "PATCH",
                        &path,
                        v.clone(),
                        vec![field],
                    ),
                ));
            }
            for field in [
                choices(
                    "offlineBehavior",
                    "Si Mac absent",
                    vec![
                        ("Au réveil".into(), json!("run_on_wake")),
                        ("Ignorer".into(), json!("skip")),
                        ("Demander".into(), json!("ask")),
                    ],
                ),
                choices(
                    "overlapPolicy",
                    "Si déjà en cours",
                    vec![
                        ("Mettre en file".into(), json!("queue")),
                        ("Ignorer".into(), json!("skip")),
                        ("Annuler l’ancien".into(), json!("cancel_old")),
                    ],
                ),
            ] {
                rows.push(row(
                    s,
                    p,
                    &field.label.clone(),
                    form(
                        "Politique de planification",
                        "PATCH",
                        &path,
                        v.clone(),
                        vec![field],
                    ),
                ));
            }
            rows.push(row(
                s,
                p,
                "Supprimer",
                Action::Confirm("DELETE".into(), path, Value::Null),
            ));
        }
        "runs" => {
            return page(local, p, s, &format!("executions?{id}")).await;
        }
        "task-detail" => {
            let data = local.get(&format!("/tasks/{}", enc(id))).await?;
            heading = "**Détail**".into();
            for run in items(&data, "runs") {
                heading.push_str(&format!(
                    "\nExécution {} · {} · {}",
                    run["id"].as_str().unwrap_or(""),
                    run["state"].as_str().unwrap_or(""),
                    run["error"].as_str().unwrap_or("")
                ));
            }
            rows.push(row(
                s,
                p,
                "Journal",
                Action::Menu(format!("journal?{id}")),
            ));
            for event in items(&data, "events").into_iter().rev().take(20) {
                heading.push_str(&format!(
                    "\n• {}\n{}",
                    label(&event),
                    event["content"].as_str().unwrap_or("")
                ));
            }
            for key in ["inputs", "outputs"] {
                for io in items(&data, key) {
                    heading.push_str(&format!(
                        "\n{} · {} · {}",
                        if key == "inputs" { "Entrée" } else { "Sortie" },
                        io["name"].as_str().unwrap_or("Fichier"),
                        io["mimeType"].as_str().unwrap_or("")
                    ));
                    if let Some(aid) = io["artifact"]["id"].as_str() {
                        rows.push(row(s, p, label(&io), Action::Artifact(aid.into())));
                    }
                }
            }
            rows.push(row(s, p, "Retour", Action::Task(id.into())));
        }
        "artifact" => {
            let v = local.get(&format!("/artifacts/{}", enc(id))).await?;
            heading = format!(
                "**{}**\n{} · {} octets\nValidation : {}\n{}",
                label(&v),
                v["mimeType"].as_str().unwrap_or(""),
                v["size"],
                presentation::state(v["validationStatus"].as_str().unwrap_or("")),
                v["validationNotes"].as_str().unwrap_or("")
            );
            rows.push(row(
                s,
                p,
                "Télécharger",
                Action::Artifact(id.into()),
            ));
            for version in items(&v, "versions") {
                if let Some(id) = version["id"].as_str() {
                    rows.push(row(
                        s,
                        p,
                        &format!(
                            "Version {} · {}",
                            version["version"],
                            version["fileName"].as_str().unwrap_or(label(&version))
                        ),
                        Action::Artifact(id.into()),
                    ));
                }
            }
            rows.push(row(
                s,
                p,
                "Supprimer",
                Action::Confirm(
                    "DELETE".into(),
                    format!("/artifacts/{}", enc(id)),
                    Value::Null,
                ),
            ));
        }
        "plugins" | "skills" | "integrations" => {
            let v = parity::catalog_values(&local.get("/catalog").await?, kind)
                .into_iter()
                .find(|v| {
                    (v["id"] == id || v["slug"] == id) && (scope.is_empty() || v["scope"] == scope)
                })
                .ok_or_else(auth::invalid)?;
            let path = format!("/{}/{}", kind, enc(id));
            heading = format!(
                "**{}**\n{}\nVersion : {}\n{}",
                label(&v),
                v["description"].as_str().unwrap_or(""),
                v["version"].as_str().unwrap_or("—"),
                if v["requiresMacConfiguration"] == true {
                    "La connexion de ce compte se configure sur le Mac, comme avec Bob Mobile."
                } else {
                    ""
                }
            );
            for (key, title) in [
                ("permissions", "Permissions"),
                ("capabilities", "Capacités"),
                ("tools", "Outils"),
                ("configuration", "Configuration"),
            ] {
                let values = items(&v, key)
                    .into_iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect::<Vec<_>>();
                if !values.is_empty() {
                    heading.push_str(&format!("\n{title} : {}", values.join(", ")));
                }
            }
            if kind == "skills" {
                heading.push_str(&format!(
                    "\nPortée : {}",
                    v["scope"].as_str().unwrap_or("—")
                ));
                for child in items(&v, "childSkills") {
                    if let Some(slug) = child["slug"].as_str() {
                        rows.push(row(
                            s,
                            p,
                            label(&child),
                            Action::View(
                                format!("skills@{}", child["scope"].as_str().unwrap_or(scope)),
                                slug.into(),
                            ),
                        ));
                    }
                }
                if let Some(parent) = v["parentSlug"].as_str() {
                    rows.push(row(
                        s,
                        p,
                        "‹ Parent",
                        Action::View(format!("skills@{scope}"), parent.into()),
                    ));
                }
            }
            if kind == "integrations" {
                heading.push_str(&format!(
                    "\nConnecté : {} · Autorisations suffisantes : {}\nCompte : {}",
                    if v["connected"] == true { "Oui" } else { "Non" },
                    if v["scopeSatisfied"] == true {
                        "Oui"
                    } else {
                        "Non"
                    },
                    v["accountLabel"].as_str().unwrap_or("—")
                ));
            }
            if kind != "integrations" {
                rows.push(row(
                    s,
                    p,
                    if v["enabled"] == true {
                        "Désactiver"
                    } else {
                        "Activer"
                    },
                    Action::Confirm(
                        "PATCH".into(),
                        path.clone(),
                        if kind == "skills" {
                            json!({"enabled":v["enabled"]!=true,"scope":v["scope"]})
                        } else {
                            json!({"enabled":v["enabled"]!=true})
                        },
                    ),
                ));
            }
            rows.push(row(
                s,
                p,
                if v["favorite"] == true {
                    "Retirer favori"
                } else {
                    "Favori"
                },
                Action::Confirm(
                    "PATCH".into(),
                    path.clone(),
                    if kind == "skills" {
                        json!({"favorite":v["favorite"]!=true,"scope":v["scope"]})
                    } else {
                        json!({"favorite":v["favorite"]!=true})
                    },
                ),
            ));
            if kind == "plugins" && v["canUpdate"] == true {
                heading.push_str("\nUne mise à jour doit être installée sur Desktop : le service Remote actuel ne fournit pas cette opération.");
            }
        }
        _ => return Err(AppError::ValidationFailed("Vue inconnue.".into())),
    }
    let (title, action) = match kind {
        "chat-settings" => ("Conversation", Action::View("chat".into(), id.into())),
        "project-settings" => ("Projet", Action::View("project".into(), id.into())),
        "chat" => ("Conversations", Action::Menu("conversations".into())),
        "project" => ("Projets", Action::Menu("projets".into())),
        "schedule" | "runs" => ("Planning", Action::Menu("planifie".into())),
        "task-detail" => ("Activité", Action::Task(id.into())),
        "artifact" => ("Fichiers", Action::Menu("fichiers".into())),
        _ => ("Extensions", Action::Menu(format!("gestion-{kind}"))),
    };
    back(s, p, &mut rows, title, action);
    Ok((heading, rows))
}
pub(super) async fn history(
    local: &LocalApi,
    p: &Pair,
    s: &mut Session,
    cid: &str,
    cursor: Option<&str>,
) -> AppResult<(String, Vec<Vec<Value>>)> {
    let data = local
        .get(&format!(
            "/conversations/{}/messages?limit=6{}",
            enc(cid),
            cursor
                .map(|c| format!("&cursor={}", enc(c)))
                .unwrap_or_default()
        ))
        .await?;
    let mut rows = vec![];
    let mut heading = "**Historique**".to_owned();
    for message in items(&data, "messages") {
        heading.push_str(&format!(
            "\n\n**{}** · {}\n{}",
            if message["author"] == "user" {
                "Vous"
            } else {
                "Bob"
            },
            presentation::when(message["createdAt"].as_str().unwrap_or("")),
            message["content"].as_str().unwrap_or("")
        ));
        if message["author"] == "user" {
            if let Some(id) = message["id"].as_str() {
                let snapshot =
                    parity::with_runtime_defaults(&s.composer, &local.get("/bootstrap").await?);
                let mut body = parity::composer_body(&snapshot, "", vec![]);
                body["projectId"] = Value::Null;
                body["_telegramMentions"] = json!(s.composer.mentions);
                rows.push(row(
                    s,
                    p,
                    "Modifier et renvoyer ce message",
                    form(
                        "Modifier puis renvoyer",
                        "POST",
                        &format!("/conversations/{}/messages/{}/resend", enc(cid), enc(id)),
                        body,
                        vec![text("prompt", "Nouveau contenu du message")],
                    ),
                ));
            }
        }
        heading.push_str(&parity::message_details(&message));
        rows.extend(apps::buttons(s, p, &message["toolsUsed"]));
        if !apps::has_apps(&message["toolsUsed"]) && !maps::specs(&message["toolsUsed"]).is_empty() {
            if let Some(id) = message["id"].as_str() {
                rows.push(row(
                    s,
                    p,
                    "Cartes et itinéraires",
                    Action::MapPage(id.into(), 0, 0),
                ));
            }
        }
        for file in items(&message, "artifacts") {
            if let Some(id) = file["id"].as_str() {
                rows.push(row(
                    s,
                    p,
                    &format!("📎 {}", file["fileName"].as_str().unwrap_or(label(&file))),
                    Action::Artifact(id.into()),
                ));
            }
        }
    }
    if let Some(cursor) = data["nextCursor"].as_str() {
        rows.push(row(
            s,
            p,
            "Messages plus anciens",
            Action::History(cid.into(), Some(cursor.into())),
        ));
    }
    back(
        s,
        p,
        &mut rows,
        "Conversation",
        Action::View("chat".into(), cid.into()),
    );
    Ok((heading, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    fn session() -> Session {
        Session {
            composer: Composer::default(),
            callbacks: HashMap::new(),
            generation: 1,
            pending: None,
            draft: vec![],
            collecting: false,
            queue: vec![],
            language: "fr".into(),
            preferences: controls::Preferences::default(),
        }
    }
    fn pair() -> Pair {
        Pair {
            user: 42,
            chat: 42,
            generation: 1,
        }
    }
    fn desktop() -> LocalApi {
        let router=Router::new().fallback(|request:axum::http::Request<Body>|async move{
            let value=match request.uri().path(){
                "/api/v1/conversations"=>json!({"conversations":(0..25).map(|i|json!({"conversation":{"id":format!("chat-{i}"),"title":format!("Conversation {i}")}})).collect::<Vec<_>>()}),
                "/api/v1/bootstrap"=>json!({"bobAvailable":true,"settings":{"sandboxMode":true},"ica":{"defaultModel":"local-model","models":["local-model"],"runtimes":[{"kind":"custom"}]}}),
                "/api/v1/modes"=>json!({"modes":[{"id":"ask","name":"Question"},{"id":"agent","name":"Agent"}]}),
                "/api/v1/catalog"=>json!({"plugins":[{"id":"builtin-data-analytics","name":"Data Analytics","enabled":true}],"skills":[{"id":"internal-skill-id","slug":"data-analytics","name":"Analyse","enabled":true,"childSkills":[{"slug":"data-analytics/validate-data","name":"Valider les données","enabled":true}]},{"slug":"disabled-skill","name":"Désactivé","enabled":false}],"mcpServers":[{"id":"internal-mcp-id","name":"demo-mcp","enabled":true}],"dbConnections":[{"id":"internal-db-uuid","name":"ventes-demo","enabled":true}]}),
                _=>json!({"projects":[],"tasks":[],"artifacts":[],"approvals":[],"schedules":[],"plugins":[],"skills":[],"integrations":[],"mcpServers":[],"dbConnections":[],"commands":[]}),
            };axum::Json(value)
        });
        LocalApi {
            router,
            token: "internal".into(),
        }
    }
    async fn telegram() -> (
        TelegramApi,
        Arc<Mutex<Vec<Value>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let calls = Arc::new(Mutex::new(vec![]));
        let out = calls.clone();
        let router = Router::new().fallback(move |axum::Json(body): axum::Json<Value>| {
            let calls = out.clone();
            async move {
                calls.lock().unwrap().push(body);
                axum::Json(json!({"ok":true,"result":{"message_id":123}}))
            }
        });
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        let handle = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        let mut api = TelegramApi::new("fixture-only".into());
        api.endpoint = Some(format!("http://{address}"));
        (api, calls, handle)
    }
    #[tokio::test]
    async fn language_switch_refreshes_home_menu_chrome_without_restart() {
        let local = desktop();
        let p = pair();
        for (language, conversations, settings, home_help) in [
            (
                "en",
                "Conversations",
                "Settings",
                "Write here to talk to Bob",
            ),
            (
                "es",
                "Conversaciones",
                "Ajustes",
                "Escriba aquí para hablar con Bob",
            ),
            (
                "fr",
                "Conversations",
                "Réglages",
                "Écrivez ici pour parler à Bob",
            ),
        ] {
            let mut s = session();
            s.language = language.into();
            let (text, rows) = page(&local, &p, &mut s, "accueil").await.unwrap();
            let text = controls::chrome(&s.language, &text);
            assert!(text.contains(home_help), "{language}: {text}");
            let labels = rows
                .iter()
                .flatten()
                .filter_map(|b| b["text"].as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            assert!(
                labels.iter().any(|l| l.contains(conversations)),
                "{language}: {labels:?}"
            );
            assert!(
                labels.iter().any(|l| l.contains(settings)),
                "{language}: {labels:?}"
            );
            let (settings_text, settings_rows) =
                page(&local, &p, &mut s, "reglages").await.unwrap();
            let settings_text = controls::chrome(&s.language, &settings_text);
            assert!(
                settings_text.contains(&format!("**{settings}**")),
                "{language}: {settings_text}"
            );
            let language_label = controls::text(language, "Langue");
            let language_labels = settings_rows
                .iter()
                .flatten()
                .filter_map(|b| b["text"].as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            assert!(
                language_labels.iter().any(|l| l == &language_label),
                "{language}: {language_labels:?}"
            );
            let (_, langue_rows) = page(&local, &p, &mut s, "langue").await.unwrap();
            let langue_labels = langue_rows
                .iter()
                .flatten()
                .filter_map(|b| b["text"].as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            assert!(
                langue_labels.iter().any(|l| l.contains('✓')),
                "{language}: {langue_labels:?}"
            );
        }
    }
    #[tokio::test]
    async fn every_primary_menu_uses_only_native_callback_buttons() {
        let local = desktop();
        let p = pair();
        let mut s = session();
        for name in [
            "accueil",
            "conversations",
            "archives",
            "projets",
            "taches",
            "fichiers",
            "accords",
            "planifie",
            "composeur",
            "fournisseurs",
            "modes",
            "modeles",
            "raisonnement",
            "capacites",
            "extensions",
            "commandes",
            "reglages",
            "selection-plugins",
            "gestion-skills",
        ] {
            let (text, rows) = page(&local, &p, &mut s, name).await.unwrap();
            assert!(!text.is_empty());
            let value = keyboard(rows);
            assert!(!value.to_string().contains("web_app"));
            for row in value["inline_keyboard"].as_array().unwrap() {
                for button in row.as_array().unwrap() {
                    assert!(button["callback_data"]
                        .as_str()
                        .is_some_and(|v| v.len() <= 64));
                    assert!(button.get("url").is_none());
                }
            }
        }
    }
    #[tokio::test]
    async fn capabilities_send_the_keys_expected_by_mobile_api_instead_of_database_ids() {
        let local = desktop();
        let p = pair();
        for (kind, expected) in [
            ("plugins", "builtin-data-analytics"),
            ("skills", "data-analytics"),
            ("mcpServers", "demo-mcp"),
            ("dbConnections", "ventes-demo"),
        ] {
            let mut s = session();
            page(&local, &p, &mut s, &format!("selection-{kind}"))
                .await
                .unwrap();
            assert!(s
                .callbacks
                .values()
                .any(|c| matches!(&c.action, Action::Toggle(k,id,_,_) if k==kind && id==expected)));
            assert!(!s.callbacks.values().any(
                |c| matches!(&c.action, Action::Toggle(_,id,_,_) if id.starts_with("internal-"))
            ));
        }
    }
    #[tokio::test]
    async fn capability_search_finds_nested_skills_and_preserves_selection() {
        let local = desktop();
        let p = pair();
        let mut s = session();
        s.composer.skills = vec!["data-analytics/validate-data".into()];
        let (heading, rows) = page(
            &local,
            &p,
            &mut s,
            "selection-skills?Valider%20les%20donn%C3%A9es",
        )
        .await
        .unwrap();
        assert!(heading.contains("1 résultat(s)"));
        assert!(heading.contains("Sélection : Valider les données"));
        assert!(rows
            .iter()
            .flatten()
            .any(|b| b["text"] == "✓ Valider les données"));
        assert!(s.callbacks.values().any(|c|matches!(&c.action,Action::Toggle(k,id,_,page) if k=="skills" && id=="data-analytics/validate-data" && page.contains("%20"))));
        let (_, rows) = page(&local, &p, &mut s, "selection-skills").await.unwrap();
        assert!(!rows.iter().flatten().any(|b| b["text"] == "Désactivé"));
    }
    #[tokio::test]
    async fn conversations_are_paginated_instead_of_cut_off() {
        let local = desktop();
        let p = pair();
        let mut s = session();
        let (text, rows) = page(&local, &p, &mut s, "conversations@10").await.unwrap();
        assert!(text.contains("11–15 sur 25"));
        assert!(rows
            .iter()
            .flatten()
            .any(|b| b["text"] == "11 · Conversation 10"));
        assert!(!rows
            .iter()
            .flatten()
            .any(|b| b["text"].as_str().unwrap_or("").contains("Conversation 15")));
        assert!(s
            .callbacks
            .values()
            .any(|c| matches!(&c.action,Action::Menu(page) if page=="conversations@15")));
        assert!(s
            .callbacks
            .values()
            .any(|c| matches!(&c.action,Action::Menu(page) if page=="conversations@5")));
    }

    #[tokio::test]
    async fn home_shows_conversation_title_and_actual_default_model() {
        let local = desktop();
        let p = pair();
        let mut s = session();
        s.composer.conversation = Some("chat-3".into());
        let (text, _) = page(&local, &p, &mut s, "accueil").await.unwrap();
        assert!(text.contains("Conversation 3"));
        assert!(text.contains("local-model"));
        assert!(!text.contains("chat-3"));
    }

    #[tokio::test]
    async fn home_offers_read_only_statut_widget_not_agent_start() {
        let local = desktop();
        let p = pair();
        let mut s = session();
        let (heading, rows) = page(&local, &p, &mut s, "accueil").await.unwrap();
        let labels: Vec<_> = rows
            .iter()
            .flatten()
            .filter_map(|b| b["text"].as_str())
            .collect();
        assert!(labels.iter().any(|l| l.contains("Statut Bob Work")));
        assert!(
            !labels.iter().any(|l| l.contains("Suggestions Bot") || *l == "🤖 Suggestions (widget)"),
            "Dot / Bot tips must not appear on Telegram home"
        );
        assert!(
            heading.contains("macOS") || heading.contains("Dot"),
            "home copy must clarify Dot stays on macOS"
        );
        assert!(s
            .callbacks
            .values()
            .any(|c| matches!(&c.action, Action::WidgetStatus)));
        assert!(
            !s.callbacks.values().any(|c| match &c.action {
                Action::Bot(..) => true,
                Action::Menu(page) if page.starts_with("bot") => true,
                _ => false,
            }),
            "home must not bind Dot menus or Bot actions"
        );
    }
    #[tokio::test]
    async fn a_project_form_finishes_with_a_confirmation_and_no_implicit_mutation() {
        let (api, calls, server) = telegram().await;
        let local = desktop();
        let p = pair();
        let mut s = session();
        let Action::Form(f) = form(
            "Renommer",
            "PATCH",
            "/projects/one",
            json!({}),
            vec![text("name", "Nom")],
        ) else {
            panic!()
        };
        s.pending = Some(f);
        ask(&api, &p, &mut s).await.unwrap();
        accept(&api, &local, &p, &mut s, None, json!("Projet final"))
            .await
            .unwrap();
        assert!(s.pending.is_none());
        assert!(s.callbacks.values().any(|c|matches!(&c.action,Action::Execute(method,path,body)if method=="PATCH"&&path=="/projects/one"&&body["name"]=="Projet final")));
        let sent = calls.lock().unwrap();
        assert_eq!(sent.len(), 2);
        let body = sent[1]["text"]
            .as_str()
            .or(sent[1]["rich_message"]["markdown"].as_str())
            .unwrap();
        assert!(body.contains("Projet final"));
        server.abort();
    }

    #[tokio::test]
    async fn absolute_project_paths_are_form_data_and_never_agent_prompts() {
        let (api, calls, server) = telegram().await;
        let local = desktop();
        let p = pair();
        let mut s = session();
        let Action::Form(f) = form(
            "Nouveau projet",
            "POST",
            "/projects",
            json!({}),
            project_fields(),
        ) else {
            panic!()
        };
        s.pending = Some(f);
        assert!(
            super::super::try_form_reply(&api, &local, &p, &mut s, "Test Telegram")
                .await
                .unwrap()
        );
        let path = "/Users/anis/Documents/ChatGPT/Bob Work/test Telegram";
        assert!(super::super::try_form_reply(&api, &local, &p, &mut s, path)
            .await
            .unwrap());
        let pending = s.pending.as_ref().unwrap();
        assert_eq!(pending.index, 2);
        assert_eq!(pending.body["localPath"], path);
        assert_eq!(calls.lock().unwrap().len(), 2);
        for command in [
            "/cancel",
            "/menu",
            "/cancel@BobWorkAnisDesktopBot",
            "/stop",
            "/search test",
        ] {
            assert!(
                !super::super::try_form_reply(&api, &local, &p, &mut s, command)
                    .await
                    .unwrap()
            );
        }
        assert_eq!(s.pending.as_ref().unwrap().body["localPath"], path);
        server.abort();
    }

    #[test]
    fn confirmations_describe_the_choice_without_http_routes_or_json() {
        let summary = mutation_summary(
            "POST",
            "/projects",
            &json!({"name":"Test Telegram", "localPath":"/Users/anis/Test Telegram", "objective":"Vérifier les fichiers", "pluginIds":[]}),
        );
        for expected in [
            "Créer le projet",
            "Nom",
            "Test Telegram",
            "Dossier sur le Mac",
            "/Users/anis/Test Telegram",
            "Objectif",
            "Vérifier les fichiers",
        ] {
            assert!(summary.contains(expected));
        }
        assert!(!summary.contains("POST"));
        assert!(!summary.contains("/projects"));
        assert!(!summary.contains("localPath"));
        let summary = mutation_summary(
            "POST",
            "/approvals/private-id/resolve",
            &json!({"decision":"denied","permissionDuration":"once"}),
        );
        assert!(summary.contains("Refuser"));
        assert!(summary.contains("Une seule fois"));
        assert!(!summary.contains("private-id"));
    }
    #[tokio::test]
    async fn stale_form_buttons_cannot_change_the_current_step() {
        let (api, calls, server) = telegram().await;
        let local = desktop();
        let p = pair();
        let mut s = session();
        let Action::Form(f) = form(
            "Modifier",
            "PATCH",
            "/projects/one",
            json!({}),
            vec![text("name", "Nom"), text("objective", "Objectif")],
        ) else {
            panic!()
        };
        let id = f.id.clone();
        s.pending = Some(f);
        accept(
            &api,
            &local,
            &p,
            &mut s,
            Some((id.clone(), 0)),
            json!("Premier"),
        )
        .await
        .unwrap();
        let before = calls.lock().unwrap().len();
        assert!(accept(
            &api,
            &local,
            &p,
            &mut s,
            Some((id, 0)),
            json!("Ancien bouton")
        )
        .await
        .is_err());
        assert_eq!(calls.lock().unwrap().len(), before);
        assert_eq!(s.pending.as_ref().unwrap().body["name"], "Premier");
        server.abort();
    }
    #[tokio::test]
    async fn text_cannot_replace_an_explicit_choice_button() {
        let (api, calls, server) = telegram().await;
        let local = desktop();
        let p = pair();
        let mut s = session();
        let Action::Form(f) = form(
            "Mode",
            "PATCH",
            "/settings/execution-mode",
            json!({}),
            vec![boolean("sandboxMode", "Sandbox ?")],
        ) else {
            panic!()
        };
        s.pending = Some(f);
        assert!(accept(&api, &local, &p, &mut s, None, json!("oui"))
            .await
            .is_err());
        assert!(calls.lock().unwrap().is_empty());
        server.abort();
    }
    #[tokio::test]
    async fn large_project_capability_choices_keep_selections_across_pages() {
        let (api, calls, server) = telegram().await;
        let local = desktop();
        let p = pair();
        let mut s = session();
        let field = Field {
            key: "allowedPlugins".into(),
            label: "Plugins".into(),
            kind: InputKind::Multiple(
                (0..125)
                    .map(|i| (format!("Plugin {i}"), json!(format!("p-{i}"))))
                    .collect(),
            ),
            optional: false,
        };
        let Action::Form(f) = form("Projet", "PATCH", "/projects/demo", json!({}), vec![field])
        else {
            panic!()
        };
        let id = f.id.clone();
        s.pending = Some(f);
        ask(&api, &p, &mut s).await.unwrap();
        accept(
            &api,
            &local,
            &p,
            &mut s,
            Some((id.clone(), 0)),
            json!({"toggle":"p-1"}),
        )
        .await
        .unwrap();
        accept(
            &api,
            &local,
            &p,
            &mut s,
            Some((id.clone(), 0)),
            json!({"page":120}),
        )
        .await
        .unwrap();
        accept(
            &api,
            &local,
            &p,
            &mut s,
            Some((id.clone(), 0)),
            json!({"toggle":"p-124"}),
        )
        .await
        .unwrap();
        assert_eq!(
            s.pending.as_ref().unwrap().body["allowedPlugins"],
            json!(["p-1", "p-124"])
        );
        for call in calls.lock().unwrap().iter() {
            assert!(
                call["reply_markup"]["inline_keyboard"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r.as_array().unwrap().len())
                    .sum::<usize>()
                    < 100
            );
        }
        accept(
            &api,
            &local,
            &p,
            &mut s,
            Some((id, 0)),
            json!({"done":true}),
        )
        .await
        .unwrap();
        assert!(s.callbacks.values().any(|c|matches!(&c.action,Action::Execute(_,_,body) if body["allowedPlugins"]==json!(["p-1","p-124"]))));
        server.abort();
    }
    #[test]
    fn artifact_continuation_keeps_search_category_and_project_filters() {
        let mut s = session();
        let p = pair();
        let mut rows = vec![];
        artifact_next(
            &mut s,
            &p,
            &mut rows,
            &json!({"nextCursor":"next+/="}),
            "q=rapport&category=document&projectId=demo&cursor=old",
        );
        let page = s
            .callbacks
            .values()
            .find_map(|c| {
                if let Action::Menu(page) = &c.action {
                    Some(page)
                } else {
                    None
                }
            })
            .unwrap();
        let encoded = page.strip_prefix("fichiers-suite?").unwrap();
        let decoded = url::form_urlencoded::parse(format!("q={encoded}").as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned();
        let params = url::form_urlencoded::parse(decoded.as_bytes())
            .into_owned()
            .collect::<HashMap<_, _>>();
        assert_eq!(params["q"], "rapport");
        assert_eq!(params["category"], "document");
        assert_eq!(params["projectId"], "demo");
        assert_eq!(params["cursor"], "next+/=");
    }
    #[tokio::test]
    async fn ica_modes_and_late_slash_commands_are_reachable() {
        let router=Router::new().fallback(|request:axum::http::Request<Body>|async move{
            axum::Json(if request.uri().path().ends_with("bootstrap"){json!({"ica":{"agentProvider":"ica"}})}else{json!({"commands":(0..25).map(|i|json!({"name":format!("cmd-{i}")})).collect::<Vec<_>>()})})
        });
        let local = LocalApi {
            router,
            token: "test".into(),
        };
        let p = pair();
        let mut s = session();
        page(&local, &p, &mut s, "modes").await.unwrap();
        for mode in ["auto", "ask", "plan", "orchestrator"] {
            assert!(s
                .callbacks
                .values()
                .any(|c| matches!(&c.action,Action::SetMode(id) if id==mode)));
        }
        page(&local, &p, &mut s, "commandes@20").await.unwrap();
        assert!(s
            .callbacks
            .values()
            .any(|c| matches!(&c.action,Action::Command(id) if id=="cmd-24")));
    }
    #[tokio::test]
    async fn skill_mutations_preserve_scope_and_children_are_navigable() {
        let router=Router::new().fallback(||async {axum::Json(json!({"skills":[{"id":"same","slug":"same","scope":"project","name":"Skill","enabled":true,"childSkills":[{"slug":"child","scope":"project","name":"Child"}]}]}))});
        let local = LocalApi {
            router,
            token: "test".into(),
        };
        let p = pair();
        let mut s = session();
        view(&local, &p, &mut s, "skills@project", "same")
            .await
            .unwrap();
        assert!(s.callbacks.values().any(|c|matches!(&c.action,Action::Confirm(method,path,body) if method=="PATCH" && path=="/skills/same" && body["scope"]=="project" && body["enabled"]==false)));
        assert!(s.callbacks.values().any(
            |c| matches!(&c.action,Action::View(kind,id) if kind=="skills@project" && id=="child")
        ));
    }
    #[test]
    fn same_named_conversations_have_distinct_topics_dates_and_bound_actions() {
        let data = json!({"conversations":[
            {"conversation":{"id":"first","title":"Telegram"},"firstUserMessage":"@mcp:maps Trouver un trajet vers Lyon","lastMessagePreview":"Un trajet a été trouvé","lastMessageAt":"2026-12-14T12:00:00Z","projectName":"Déplacements"},
            {"conversation":{"id":"second","title":"Telegram"},"firstUserMessage":"Préparer un budget de rénovation","lastMessagePreview":"Budget estimé","lastMessageAt":"2026-12-14T13:00:00Z"},
            {"conversation":{"id":"custom","title":"Essais Dots"},"firstUserMessage":"Conserver ce titre","lastMessagePreview":"Suivi du projet"}
        ]});
        let mut s = session();
        let p = pair();
        let mut rows = vec![];
        let text = conversations(
            &mut s,
            &p,
            &mut rows,
            conversation_values(&data),
            0,
            "conversations",
        );
        assert!(text.contains("Trouver un trajet vers Lyon"));
        assert!(text.contains("Préparer un budget de rénovation"));
        assert!(text.contains("Déplacements · 14/12 13:00"));
        assert!(text.contains("Sans projet · 14/12 14:00"));
        assert!(text.contains("Essais Dots"));
        let labels = rows
            .iter()
            .flatten()
            .filter_map(|v| v["text"].as_str())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(labels.len(), 3);
        for id in ["first", "second", "custom"] {
            assert!(s
                .callbacks
                .values()
                .any(|c| matches!(&c.action,Action::SelectChat(value) if value==id)));
        }
        assert_eq!(
            data["conversations"][0]["conversation"]["title"],
            "Telegram"
        );
    }
    #[tokio::test]
    async fn simplified_home_keeps_all_controls_reachable() {
        let local = desktop();
        let p = pair();
        let mut s = session();
        let required = [
            "accueil",
            "conversations",
            "archives",
            "projets",
            "taches",
            "accords",
            "fichiers",
            "fichiers-types",
            "planifie",
            "composeur",
            "reglages",
            "extensions",
            "commandes",
            "capacites",
            "modeles",
            "modes",
            "raisonnement",
            "fournisseurs",
            "file-attente",
            "pieces-jointes",
            "langue",
        ];
        let mut seen = std::collections::HashSet::new();
        let mut pending = vec!["accueil".to_string()];
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let (text, rows) = page(&local, &p, &mut s, &name).await.unwrap();
            assert!(!text.contains("Bob Desktop ·"));
            for button in rows.iter().flatten() {
                if let Some(callback) = button["callback_data"]
                    .as_str()
                    .and_then(|key| s.callbacks.get(key))
                {
                    if let Action::Menu(next) = &callback.action {
                        if required.contains(&next.as_str()) {
                            pending.push(next.clone());
                        }
                    }
                }
            }
        }
        for name in required {
            assert!(seen.contains(name), "Menu inaccessible : {name}");
        }
    }
    #[test]
    fn cancelling_forms_returns_to_the_resource_and_deletes_return_to_the_list() {
        assert!(
            matches!(return_action("/projects/demo",&json!({})),Action::View(kind,id) if kind=="project" && id=="demo")
        );
        assert!(
            matches!(after_action("DELETE","/conversations/demo",&Value::Null),Action::Menu(page) if page=="conversations")
        );
        assert!(
            matches!(return_action("/skills/test%2Fchild",&json!({"scope":"project"})),Action::View(kind,id) if kind=="skills@project" && id=="test/child")
        );
    }
}
