//! Career / job-offer watch: standing Dot responsibility with hard ESN/SSII exclusion.
//! Discovery stays read-only; live search runs via delegated research when tools exist.
//! When the watch is already enabled, research auto-starts — no « confirme pour lancer ».

use super::models::{MoveGoal, MoveSource, Proposal};
use serde::{Deserialize, Serialize};

/// Stable note / source id prefix for the saved watch preference.
pub const CRITERIA_NOTE_ID: &str = "job_watch:criteria";
pub const SOURCE_ID: &str = "job_watch:criteria";
pub const DEFAULT_GOAL_TITLE: &str = "Veille offres — client final";
pub const RESEARCH_INTERVAL_HOURS: i64 = 8;

const DEFAULT_ROLES: &[&str] = &[
    "architecte solution",
    "architecte cloud",
    "architecte IA",
    "tech lead",
];

/// Hard-exclude staffing / ESN / SSII patterns (employer or offer text).
#[allow(dead_code)]
const STAFFING_MARKERS: &[&str] = &[
    "esn",
    "ssii",
    "ss2i",
    "ett",
    "staffing",
    "portage salarial",
    "cabinet de recrutement",
    "cabinet de staffing",
    "société de services",
    "societe de services",
    "prestataire informatique",
    "en prestation",
    "mission chez le client",
    "en régie",
    "en regie",
    "assistance technique",
    "tma ",
    " body shopping",
    "bodyshopping",
    "interim",
    "intérim",
    "freelance marketplace",
    "plateforme de freelances",
];

/// Well-known French ESN / SSII / staffing brands (employer name match).
#[allow(dead_code)]
const STAFFING_EMPLOYERS: &[&str] = &[
    "capgemini",
    "accenture",
    "sopra steria",
    "soprasteria",
    "atos",
    "alten",
    "altran",
    "cgi",
    "devoteam",
    "wavestone",
    "inetum",
    "neurones",
    "aubay",
    "sii ",
    "sqli",
    "asték",
    "astek",
    "keyrus",
    "hardis",
    "orange business",
    "ibm consulting",
    "deloitte",
    "ey ",
    "pwc",
    "kpmg",
    "malt",
    "comatch",
    "free-work",
    "freework",
    "freelance.com",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct JobWatchCriteria {
    pub roles: Vec<String>,
    /// e.g. Île-de-France / région parisienne
    pub location: String,
    /// Hard filter: final client only (no ESN / SSII / staffing).
    pub final_client_only: bool,
    /// Prefer / highlight 100% remote — not a hard exclude.
    pub prefer_remote: bool,
    /// Optional salary preference already in memory (never invent).
    pub salary_hint: Option<String>,
    pub contract: Option<String>,
}

impl Default for JobWatchCriteria {
    fn default() -> Self {
        Self {
            roles: DEFAULT_ROLES.iter().map(|s| (*s).to_string()).collect(),
            location: "Île-de-France (région parisienne)".into(),
            final_client_only: true,
            prefer_remote: true,
            salary_hint: None,
            contract: None,
        }
    }
}

impl JobWatchCriteria {
    pub fn default_instruction(&self) -> String {
        let roles = self.roles.join(" / ");
        let remote = if self.prefer_remote {
            "Le 100 % remote est un vrai plus : le souligner, sans en faire un filtre dur."
        } else {
            "Le remote n’est pas prioritaire."
        };
        let salary = self
            .salary_hint
            .as_ref()
            .map(|s| format!(" Préférence package déjà notée : {s}."))
            .unwrap_or_default();
        let contract = self.contract.as_deref().map(|s|format!(" Contrat obligatoire : {s}. ")).unwrap_or_default();
        format!(
            "Veille emplois (job watch) : proposer de temps en temps 1–2 offres pour {roles}, localisation {location}. \
{contract}\
Employeur = client final uniquement — exclure ESN, SSII, cabinets de staffing / recrutement et missions en prestation. \
{remote}{salary} \
La veille est déjà autorisée : rechercher et présenter 1–2 offres, sans redemander confirmation pour lancer. \
S’il y a des offres : titre, employeur, pourquoi ça colle, note remote, lien si disponible, puis « Tu veux que je prépare le CV / compare le package ? ». \
S’il n’y a rien de solide : une ou deux phrases honnêtes (« rien de solide pour l’instant ») — sans meta sur la confirmation, sans proposer le CV. \
S’appuyer sur l’historique de conversation et, si disponibles, recherche web / outils MCP. Ne pas inventer d’offres.",
            roles = roles,
            location = self.location,
            remote = remote,
            salary = salary,
        )
    }

    pub fn criteria_summary(&self) -> String {
        format!(
            "Rôles: {}. Lieu: {}. Client final uniquement: {}. Remote 100% = plus: {}.{}{}",
            self.roles.join(" / "),
            self.location,
            if self.final_client_only { "oui" } else { "non" },
            if self.prefer_remote { "oui" } else { "non" },
            self.salary_hint
                .as_ref()
                .map(|s| format!(" Package: {s}."))
                .unwrap_or_default(),
            self.contract.as_deref().map(|s|format!(" Contrat : {s}.")).unwrap_or_default()
        )
    }
}

/// Detect an ongoing job-watch responsibility from title/instruction text.
pub fn is_job_watch_text(title: &str, instruction: &str) -> bool {
    let blob = format!("{title}\n{instruction}").to_ascii_lowercase();
    let has_job = [
        "job watch",
        "veille emploi",
        "veille offres",
        "offre d'emploi",
        "offres d'emploi",
        "offre emploi",
        "recherche d'emploi",
        "surveiller les offres",
        "surveille les offres",
        "client final",
        "architecte solution",
        "architecte cloud",
        "architecte ia",
        "tech lead",
    ]
    .iter()
    .any(|m| blob.contains(m));
    let careerish = ["emploi", "offre", "recrut", "career", "job ", "poste "]
        .iter()
        .any(|m| blob.contains(m));
    has_job
        || (careerish
            && (blob.contains("esn")
                || blob.contains("ssii")
                || blob.contains("client final")
                || blob.contains("remote")
                || blob.contains("île-de-france")
                || blob.contains("ile-de-france")
                || blob.contains("paris")))
}

pub fn find_job_watch_goal(goals: &[MoveGoal]) -> Option<&MoveGoal> {
    goals
        .iter()
        .find(|g| g.input.enabled && is_job_watch_text(&g.input.title, &g.input.instruction))
}

/// True when any job-watch goal exists (active or paused) — used to respect pause/remove.
pub fn any_job_watch_goal(goals: &[MoveGoal]) -> bool {
    goals
        .iter()
        .any(|g| is_job_watch_text(&g.input.title, &g.input.instruction))
}

/// Free-form text (history message, note) that implies career / job-watch intent.
pub fn text_suggests_career_intent(text: &str) -> bool {
    is_job_watch_text("", text)
}

/// Recent user messages mention architect jobs / client-final careers, etc.
pub fn history_suggests_career_watch(db: &crate::db::Database) -> crate::error::AppResult<bool> {
    let conn = db.connection();
    let mut stmt = conn.prepare(
        "SELECT content FROM messages m
         JOIN conversations c ON c.id = m.conversation_id
         WHERE c.archived = 0 AND m.author = 'user' AND m.send_state = 'sent'
           AND NOT EXISTS(SELECT 1 FROM moves_agents a WHERE a.conversation_id = c.id)
         ORDER BY m.created_at DESC LIMIT 80",
    )?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.iter().any(|content| text_suggests_career_intent(content)))
}

/// True when a Move/proposal is grounded in the standing job-watch source.
pub fn sources_include_job_watch<'a>(sources: impl IntoIterator<Item = &'a MoveSource>) -> bool {
    sources
        .into_iter()
        .any(|s| s.kind == "job_watch" || s.id.starts_with("job_watch:"))
}

/// Opted-in job watch may auto-prepare research even if autonomy is still « suggest ».
pub fn allows_autonomous_research(job_watch_enabled: bool, autonomy: &str, sources: &[MoveSource]) -> bool {
    autonomy == "prepare"
        || (job_watch_enabled && sources_include_job_watch(sources))
}

/// Parse criteria from a free-form goal instruction; falls back to defaults.
pub fn criteria_from_instruction(instruction: &str) -> JobWatchCriteria {
    let mut criteria = JobWatchCriteria::default();
    let lower = instruction.to_ascii_lowercase();
    if lower.contains("cdi") { criteria.contract=Some("CDI".into()); }
    else if lower.contains("cdd") { criteria.contract=Some("CDD".into()); }
    let requested_roles: Vec<String> = DEFAULT_ROLES.iter().filter(|role| lower.contains(**role)).map(|role| (*role).to_owned()).collect();
    if !requested_roles.is_empty() { criteria.roles = requested_roles; }
    if lower.contains("pas de remote") || lower.contains("présentiel uniquement") {
        criteria.prefer_remote = false;
    }
    if lower.contains("esn accept") || lower.contains("ssii accept") || lower.contains("prestataire ok")
    {
        criteria.final_client_only = false;
    }
    // Optional salary already stated (do not invent).
    for marker in ["~85", "85k", "85 k", "85000", "85 000"] {
        if lower.contains(marker) {
            criteria.salary_hint = Some("~85k".into());
            break;
        }
    }
    criteria
}

#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)] // Used by tests + future structured offer parsing from research.
pub struct JobOfferCandidate {
    pub title: String,
    pub employer: String,
    pub why_fit: String,
    pub remote_note: Option<String>,
    pub link: Option<String>,
    pub location: Option<String>,
    /// Raw blurb used for ESN detection (description / company type).
    pub blurb: String,
}

/// True when employer / offer looks like ESN, SSII, staffing or placement.
#[allow(dead_code)]
pub fn is_staffing_or_esn(employer: &str, title: &str, blurb: &str) -> bool {
    let hay = format!("{employer}\n{title}\n{blurb}").to_ascii_lowercase();
    if STAFFING_MARKERS.iter().any(|m| hay.contains(m)) {
        return true;
    }
    let employer_l = employer.to_ascii_lowercase();
    STAFFING_EMPLOYERS.iter().any(|brand| {
        let b = brand.trim();
        !b.is_empty() && employer_l.contains(b)
    })
}

#[allow(dead_code)]
pub fn accepts_offer(criteria: &JobWatchCriteria, offer: &JobOfferCandidate) -> bool {
    if criteria.final_client_only && is_staffing_or_esn(&offer.employer, &offer.title, &offer.blurb) {
        return false;
    }
    true
}

/// Prefer remote offers when ranking (plus, not hard filter).
#[allow(dead_code)]
pub fn remote_boost(offer: &JobOfferCandidate) -> i32 {
    let blob = format!(
        "{} {}",
        offer.remote_note.as_deref().unwrap_or(""),
        offer.blurb
    )
    .to_ascii_lowercase();
    if blob.contains("100% remote")
        || blob.contains("100 % remote")
        || blob.contains("full remote")
        || blob.contains("télétravail complet")
        || blob.contains("teletravail complet")
        || blob.contains("fully remote")
    {
        2
    } else if blob.contains("remote") || blob.contains("télétravail") || blob.contains("teletravail")
    {
        1
    } else {
        0
    }
}

#[allow(dead_code)]
pub fn filter_and_rank(
    criteria: &JobWatchCriteria,
    mut offers: Vec<JobOfferCandidate>,
) -> Vec<JobOfferCandidate> {
    offers.retain(|o| accepts_offer(criteria, o));
    offers.sort_by(|a, b| {
        remote_boost(b)
            .cmp(&remote_boost(a))
            .then_with(|| a.title.cmp(&b.title))
    });
    offers
}

/// Honest empty-watch copy: no confirmation meta, no CV ask without offers.
pub fn empty_offers_message() -> &'static str {
    "Rien de solide pour l’instant côté client final (ESN / SSII exclus). Je continue la veille et te préviens dès qu’une piste tient la route."
}

/// Detect empty / no-offer research outcomes (including awkward LLM meta).
pub fn looks_like_empty_offers(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let has_offer_signal = lower.contains("http://")
        || lower.contains("https://")
        || lower.contains("lien :")
        || lower.contains("pourquoi ça colle")
        || (lower.contains("—")
            && (lower.contains("architecte")
                || lower.contains("tech lead")
                || lower.contains("client final"))
            && !lower.contains("pas trouvé")
            && !lower.contains("rien de"));
    if has_offer_signal && !lower.contains("pas trouvé") && !lower.contains("rien de solide") {
        return false;
    }
    lower.contains("pas trouvé d")
        || lower.contains("aucune offre")
        || lower.contains("rien de solide")
        || lower.contains("rien de fiable")
        || lower.contains("n’ai pas trouvé")
        || lower.contains("n'ai pas trouvé")
        || (lower.contains("pour l’instant") && lower.contains("offre") && lower.contains("pas"))
}

/// Strip confirmation meta + CV ask from empty job-watch results.
pub fn sanitize_job_watch_result(raw: &str) -> String {
    let text = super::humanize::sanitize_bot_message(raw.trim());
    if text.is_empty() || looks_like_empty_offers(&text) {
        return empty_offers_message().into();
    }
    let mut cleaned = text;
    for needle in [
        "j’ai relancé la recherche toute seule",
        "j'ai relancé la recherche toute seule",
        "plus besoin de confirmer pour lancer",
        "plus besoin de confirmer",
        "ta veille est déjà active",
        "dès que vous confirmez",
        "confirme pour lancer",
    ] {
        if let Some(idx) = cleaned.to_ascii_lowercase().find(needle) {
            // Drop the sentence containing the meta phrase.
            let start = cleaned[..idx].rfind(['.', '\n']).map(|i| i + 1).unwrap_or(0);
            let end = cleaned[idx..]
                .find(['.', '\n'])
                .map(|i| idx + i + 1)
                .unwrap_or(cleaned.len());
            cleaned = format!("{}{}", &cleaned[..start], &cleaned[end..])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
    if looks_like_empty_offers(&cleaned) {
        return empty_offers_message().into();
    }
    cleaned.trim().to_string()
}

/// Dot-style French suggestion for 1–2 offers (user-facing, no meta).
#[allow(dead_code)]
pub fn format_offers_suggestion(offers: &[JobOfferCandidate], prefer_remote: bool) -> String {
    let take = offers.iter().take(2).collect::<Vec<_>>();
    if take.is_empty() {
        return empty_offers_message().into();
    }
    let mut parts = Vec::new();
    parts.push("J’ai repéré des pistes côté **client final** qui collent à ta veille :".into());
    for offer in take {
        let remote = offer
            .remote_note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                if prefer_remote && remote_boost(offer) >= 2 {
                    Some("100 % remote (plus)".into())
                } else if remote_boost(offer) >= 1 {
                    Some("remote possible".into())
                } else {
                    None
                }
            });
        let mut block = format!("**{} — {}**", offer.title.trim(), offer.employer.trim());
        let mut meta = Vec::new();
        meta.push("client final".into());
        if let Some(loc) = offer.location.as_deref().filter(|s| !s.is_empty()) {
            meta.push(loc.to_string());
        }
        if let Some(r) = &remote {
            meta.push(format!("**{r}**"));
        }
        block.push_str(&format!("\n{}", meta.join(" · ")));
        if !offer.why_fit.trim().is_empty() {
            block.push_str(&format!("\nPourquoi ça colle : {}", offer.why_fit.trim()));
        }
        if let Some(link) = offer.link.as_deref().filter(|s| !s.is_empty()) {
            block.push_str(&format!("\nLien : {link}"));
        }
        parts.push(block);
    }
    parts.push(
        "Tu veux que je prépare le CV / compare le package ?".into(),
    );
    parts.join("\n\n")
}

/// Research action for discovery / delegated Ask when the watch is active.
pub fn research_action_prompt(criteria: &JobWatchCriteria) -> String {
    let roles = criteria.roles.join(" / ");
    let remote = if criteria.prefer_remote {
        "Souligner le 100 % remote quand c’est le cas (plus, pas filtre dur)."
    } else {
        "Ne pas prioriser le remote."
    };
    let salary = criteria
        .salary_hint
        .as_ref()
        .map(|s| format!(" Si un package est cité et proche de {s}, le mentionner ; ne jamais inventer un salaire."))
        .unwrap_or_else(|| " Ne jamais inventer un salaire.".into());
    let contract=criteria.contract.as_deref().map(|s|format!("en {s}")).unwrap_or_default();
    format!(
        "Recherche en lecture seule 1–2 offres d’emploi récentes {contract} pour : {roles} ; localisation {location}. \
Employeur = client final uniquement — exclure ESN, SSII, cabinets de staffing/recrutement, portage, marketplaces freelance et missions « en prestation / régie ». \
{remote}{salary} \
Utilise web_search pour découvrir les offres, puis web_fetch pour ouvrir les pages de recrutement officielles des employeurs. Une piste de recherche ou un extrait ne prouve pas qu’une offre existe encore. \
Vérifie le titre, l’employeur direct, le contrat demandé, la localisation en Île-de-France et la validité actuelle. Écarte les pages fermées ou expirées, les employeurs anonymes et les intermédiaires. \
Pour chaque offre retenue : titre, employeur, contrat, lieu, pourquoi ça correspond, télétravail et salaire seulement s’ils sont publiés, lien exact de l’annonce vérifiée. \
Ne fabrique jamais une URL et ne recycle pas une ancienne annonce de l’historique sans rouvrir sa page actuelle. \
La veille est déjà autorisée : exécute la recherche et rends le résultat — ne demande pas de confirmer le lancement, et n’écris pas de meta (« j’ai relancé », « plus besoin de confirmer »). \
S’il y a 1–2 offres : termine exactement par « Tu veux que je prépare le CV / compare le package ? ». \
S’il n’y a rien de solide : réponds seulement « Rien de solide pour l’instant côté client final. Je continue la veille et te préviens dès qu’une piste tient la route. » — sans question CV, sans meta. \
N’invente aucune offre.",
        roles = roles,
        location = criteria.location,
        remote = remote,
        salary = salary,
    )
}

/// Fallback discovery tip when a job-watch goal is active and nothing stronger exists.
pub(super) fn fallback_job_watch_proposal(goal: &MoveGoal) -> Proposal {
    let criteria = criteria_from_instruction(&goal.input.instruction);
    Proposal {
        title: "Veille offres — client final".into(),
        summary: format!(
            "Recherche de 1–2 offres {} en {} directement chez des clients finaux.",
            criteria.roles.join(" / "),
            criteria.location
        ),
        why_now: "Une responsabilité de veille emplois est active — recherche autonome, sans re-confirmation.".into(),
        kind: "research".into(),
        priority: "normal".into(),
        // Above the auto-prepare threshold so an enabled watch runs without a confirm gate.
        confidence: 0.92,
        action_prompt: research_action_prompt(&criteria),
        source_ids: vec![SOURCE_ID.into(), format!("goal:{}", goal.id)],
        goal_id: Some(goal.id.clone()),
        source_quote: None,
    }
}

/// Short onboarding / chat offer (Dot register).
pub fn onboarding_offer_fr() -> &'static str {
    "Si ton historique parle déjà d’offres architecte solution / cloud / IA ou tech lead, je peux reprendre cette veille tout seul (Île-de-France, clients finaux, pas d’ESN / SSII, 100 % remote en plus). Sinon dis-moi juste « surveille les offres pour moi » — pas besoin d’activer une case par case."
}

/// Recover a queued standing lookup even when discovery produced no new card.
/// This changes only a read-only research brief, never a denied/dismissed job.
pub(super) fn pending_research(db: &crate::db::Database) -> crate::error::AppResult<Option<String>> {
    use super::{chat, context, MovesService};
    use chrono::Utc;
    use rusqlite::params;
    let settings=MovesService::settings(db)?;
    if !settings.enabled || !settings.job_watch_enabled || super::store::quiet_at(&settings,Utc::now()) { return Ok(None); }
    let owner_busy:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM tasks t JOIN moves_agents a ON a.conversation_id=t.conversation_id WHERE t.state IN ('starting','running'))",[],|r|r.get(0))?;
    if owner_busy {return Ok(None)}
    let snapshot=context::collect(db,&settings)?;
    let Some(goal)=find_job_watch_goal(&snapshot.goals) else {return Ok(None)};
    let Some(source)=snapshot.sources.iter().find(|s|s.id==SOURCE_ID) else {return Ok(None)};
    let work=MovesService::list(db)?;
    if work.iter().any(|m|m.goal_id.as_deref()==Some(&goal.id)&&matches!(m.state.as_str(),"starting"|"running"|"needs_approval")) {return Ok(None)}
    if !lookup_due(db,&goal.id,source,Utc::now())? {return Ok(None)}
    for mut item in work {
        if item.state!="suggested" || item.execution_mode.is_some() || item.kind!="research" || item.goal_id.as_deref()!=Some(&goal.id) || !is_job_watch_text(&item.title,"") {continue}
        let owner=chat::owner_of_move(db,&item)?;
        if !chat::agents(db)?.iter().any(|a|a.id==owner&&!a.paused) {continue}
        let canonical=fallback_job_watch_proposal(goal);
        item.title=canonical.title;
        item.summary=canonical.summary;
        item.action_prompt=canonical.action_prompt;
        item.confidence=canonical.confidence;
        item.sources=vec![source.clone()];
        item.updated_at=Utc::now().to_rfc3339();
        let changed=db.connection().execute("UPDATE moves SET payload=?2,updated_at=?3 WHERE id=?1 AND state='suggested'",params![item.id,serde_json::to_string(&item)?,item.updated_at])?;
        if changed==1 {return Ok(Some(item.id))}
    }
    // Standing, bounded lookups have their own cadence. They do not require
    // another general discovery call, which may have spent its daily budget.
    if MovesService::counts(db,&settings)?.1>=settings.daily_move_limit {return Ok(None)}
    let owner:String=db.connection().query_row("SELECT agent_id FROM move_goals WHERE id=?1",[&goal.id],|r|r.get(0))?;
    let canonical=fallback_job_watch_proposal(goal);
    let now=Utc::now().to_rfc3339();let id=uuid::Uuid::new_v4().to_string();
    let key=format!("career-clock:{}:{}",goal.id,Utc::now().timestamp()/(RESEARCH_INTERVAL_HOURS*3600));
    let item=super::models::Move{id:id.clone(),title:canonical.title,summary:canonical.summary,why_now:"Vérification périodique de la veille autorisée.".into(),kind:"research".into(),priority:"normal".into(),confidence:0.92,action_prompt:canonical.action_prompt,execution_mode:None,owner_agent_id:Some(owner.clone()),source_quote:None,goal_id:Some(goal.id.clone()),project_id:goal.input.project_id.clone(),sources:vec![source.clone()],evidence_keys:vec![],scope_label:None,state:"suggested".into(),feedback:None,snoozed_until:None,conversation_id:None,task_id:None,result:None,error:None,created_at:now.clone(),updated_at:now.clone()};
    let mut conn=db.connection();let tx=conn.transaction()?;
    let current:String=tx.query_row("SELECT config FROM moves_settings WHERE id=1",[],|r|r.get(0))?;
    let current:super::models::MovesSettings=serde_json::from_str(&current)?;
    let active:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM move_goals g JOIN moves_agents a ON a.id=g.agent_id WHERE g.id=?1 AND g.agent_id=?2 AND json_extract(g.config,'$.enabled')=1 AND a.paused=0)",params![goal.id,owner],|r|r.get(0))?;
    if !current.enabled||!current.job_watch_enabled||current.revision!=settings.revision||!active||super::store::quiet_at(&current,Utc::now()) {return Ok(None)}
    let used:u32=tx.query_row("SELECT count(*) FROM moves WHERE julianday(created_at)>=julianday(?1)",[super::store::day_start(&current,Utc::now())],|r|r.get(0))?;
    if used>=current.daily_move_limit {return Ok(None)}
    let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM moves WHERE dedupe_key=?1)",[&key],|r|r.get(0))?;
    if exists {return Ok(None)}
    tx.execute("INSERT INTO moves(id,dedupe_key,payload,state,created_at,updated_at) VALUES(?1,?2,?3,'suggested',?4,?4)",params![id,key,serde_json::to_string(&item)?,now])?;
    tx.commit()?;
    Ok(Some(id))
}

pub(super) fn lookup_due(db:&crate::db::Database,goal:&str,source:&MoveSource,now:chrono::DateTime<chrono::Utc>)->crate::error::AppResult<bool> {
    let rows={let c=db.connection();let mut q=c.prepare("SELECT payload,state,updated_at FROM moves WHERE json_extract(payload,'$.goalId')=?1 AND state!='suggested' ORDER BY updated_at DESC LIMIT 30")?;
        let values=q.query_map([goal],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<Result<Vec<_>,_>>()?;values};
    for (raw,state,updated) in rows {
        let item:super::models::Move=serde_json::from_str(&raw)?;
        if item.execution_mode.is_some()||!item.sources.iter().any(|s|s.id==SOURCE_ID&&s.detail.lines().next()==source.detail.lines().next()) {continue}
        if matches!(state.as_str(),"starting"|"running"|"needs_approval") {return Ok(false)}
        if chrono::DateTime::parse_from_rfc3339(&updated).is_ok_and(|time|now.signed_duration_since(time).num_hours()<RESEARCH_INTERVAL_HOURS) {return Ok(false)}
    }
    Ok(true)
}

/// Only standing background research is silent on empty results and failures.
/// Explicit user requests still receive their normal answer and approvals.
pub(super) fn is_autonomous_lookup(item: &super::models::Move) -> bool {
    item.execution_mode.is_none() && sources_include_job_watch(&item.sources)
}

fn result_urls(text: &str) -> std::collections::BTreeSet<String> {
    regex::Regex::new(r#"https?://[^\s<>\[\]()\"']+"#).unwrap().find_iter(text).filter_map(|m| {
        let mut url=url::Url::parse(m.as_str().trim_end_matches(['.',',',';'])).ok()?;
        let host=url.host_str()?.to_ascii_lowercase();
        if ["google.com","bing.com","duckduckgo.com","search.brave.com"].iter().any(|s|host==*s||host.ends_with(&format!(".{s}"))) {return None}
        let pairs=url.query_pairs().filter(|(k,_)|!k.starts_with("utm_")).map(|(k,v)|(k.into_owned(),v.into_owned())).collect::<Vec<_>>();
        url.set_query(None);url.set_fragment(None);
        if !pairs.is_empty() {url.query_pairs_mut().extend_pairs(pairs);}
        Some(url.into())
    }).collect()
}

pub(super) fn already_reported_urls(db:&crate::db::Database,goal:&str)->crate::error::AppResult<Vec<String>> {
    let rows={let conn=db.connection();let mut q=conn.prepare("SELECT m.content FROM moves_deliveries d JOIN messages m ON m.id=d.message_id JOIN moves w ON w.id=d.move_id WHERE json_extract(w.payload,'$.goalId')=?1")?;
        let values=q.query_map([goal],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;values};
    Ok(rows.iter().flat_map(|s|result_urls(s)).collect::<std::collections::BTreeSet<_>>().into_iter().collect())
}

fn offer_field(block:&str,label:&str)->Option<String> {
    let pattern=format!(r"(?im)^\s*[-*]?\s*\*{{0,2}}(?:{})\*{{0,2}}(?:\s*:\s*|\s+)(.+)$",label);
    let re=regex::Regex::new(&pattern).ok()?;
    let value=re.captures(block)?.get(1)?.as_str().trim().trim_matches('*').trim();
    (!value.is_empty() && !value.contains("http://") && !value.contains("https://")).then(||value.chars().take(300).collect())
}

/// Treat each offer independently: one bad/garbled lead must not discard a
/// different verified offer, and auxiliary unverified links must not be sent.
fn verified_offer_blocks(raw:&str,verified:&std::collections::BTreeSet<String>,seen:&std::collections::BTreeSet<String>,contract_filter:Option<&str>)->Option<Option<String>> {
    let boundary=regex::Regex::new(r"(?im)^(?:#{1,4}\s+(?:\d+[.)]?\s+|offre\s+\d+)|\*\*offre\s+\d+)[^\n]*$").ok()?;
    let starts=boundary.find_iter(raw).map(|m|m.start()).collect::<Vec<_>>();
    if starts.is_empty() || !starts.iter().any(|start|offer_field(&raw[*start..],"Titre").is_some()) {return None}
    let mut selected=vec![];
    for (index,start) in starts.iter().enumerate() {
        let block=&raw[*start..starts.get(index+1).copied().unwrap_or(raw.len())];
        let links=result_urls(block);
        if links.iter().any(|url|seen.contains(url)) {continue}
        let Some(url)=links.iter().find(|url|verified.contains(*url)) else{continue};
        let Some(title)=offer_field(block,"Titre") else{continue};
        let Some(employer)=offer_field(block,"Employeur") else{continue};
        let Some(contract)=offer_field(block,"Contrat") else{continue};
        let Some(location)=offer_field(block,"Lieu|Localisation") else{continue};
        let contract_l=contract.to_lowercase();
        if contract_filter.is_some_and(|expected|!contract_l.contains(&expected.to_lowercase()) && !(expected=="CDI" && contract_l.contains("permanent contract"))) {continue}
        // Format only complete labelled fields. No budgets, progress narration,
        // malformed second entry or unverified auxiliary link reaches Bot.
        let mut body=format!("**{title} — {employer}**\n{contract} · {location}");
        if let Some(why)=offer_field(block,"Pourquoi ça correspond") {body.push_str(&format!("\n{why}"));}
        for (pattern,label) in [("Salaire(?: publié)?","Salaire"),("Télétravail","Télétravail"),("Date(?: de publication)?","Publication"),("Réserve","Réserve")] {
            if let Some(value)=offer_field(block,pattern) {
                let lower=value.to_lowercase();
                if !["non publié","non mentionné","non précisé","inconnu"].iter().any(|word|lower.contains(word)) {
                    body.push_str(&format!("\n{label} : {value}"));
                }
            }
        }
        body.push_str(&format!("\n[Voir l’offre]({url})"));
        selected.push(body);
        if selected.len()==2 {break}
    }
    Some((!selected.is_empty()).then(||selected.join("\n\n")))
}

/// An unsolicited job tip needs a primary page actually read during this task.
/// Empty results and repeated links stay in the work history without alerts.
pub(super) fn notification(db:&crate::db::Database,item:&super::models::Move)->crate::error::AppResult<Option<String>> {
    let Some(raw)=item.result.as_deref() else{return Ok(None)};
    if looks_like_empty_offers(raw) {return Ok(None)}
    let goal=super::MovesService::goals(db)?.into_iter().find(|g|Some(&g.id)==item.goal_id.as_ref()&&g.input.enabled);
    let Some(goal)=goal else {return Ok(None)};
    let criteria=criteria_from_instruction(&goal.input.instruction);
    let fetched={let conn=db.connection();let mut q=conn.prepare("SELECT content FROM task_events WHERE task_id=?1 AND tool_name='web_fetch' AND event_type='tool_finished'")?;
        let rows=q.query_map([item.task_id.as_deref().unwrap_or("")],|r|r.get::<_,Option<String>>(0))?.collect::<Result<Vec<_>,_>>()?;rows};
    let mut verified=std::collections::BTreeSet::new();
    for body in fetched.into_iter().flatten() {
        let Ok(value)=serde_json::from_str::<serde_json::Value>(&body) else{continue};
        if value["ok"]!=true {continue}
        let page=value["content"].as_str().unwrap_or("");
        // Exclude portal menus (which can contain CDI and every location even
        // when the actual vacancy is an internship in a different country).
        let heading=regex::Regex::new(r"(?im)^#{1,2} [^\n]*architect[^\n]*$").unwrap();
        let page=heading.find(page).map_or(page,|m|&page[m.start()..]);
        let text=page.to_lowercase();
        if !text.contains("architect") || !text.contains("solution") {continue}
        if criteria.contract.as_deref()==Some("CDI")&&!["cdi","permanent contract","permanent employment","contrat à durée indéterminée","contrat a duree indeterminee"].iter().any(|s|text.contains(s)) {continue}
        if ["cette offre n'est plus", "cette offre n’est plus", "offre expirée", "poste pourvu", "job is no longer available", "déjà pourvue", "deja pourvue", "a été pourvue", "position has been filled", "job has expired"].iter().any(|s|text.contains(s)) {continue}
        if !["paris","île-de-france","ile-de-france","saint-denis","montrouge","puteaux","courbevoie","nanterre","issy-les-moulineaux","boulogne","massy","la défense","la defense","fontenay","vincennes","noisy-le-grand","guyancourt","vélizy","velizy"].iter().any(|s|text.contains(s)) {continue}
        let url=value["url"].as_str().unwrap_or("");
        if criteria.final_client_only&&is_staffing_or_esn(url,"",&text) {continue}
        verified.extend(result_urls(url));
    }
    let links=result_urls(raw);
    let seen=already_reported_urls(db,&goal.id)?.into_iter().collect::<std::collections::BTreeSet<_>>();
    if let Some(body)=verified_offer_blocks(raw,&verified,&seen,criteria.contract.as_deref()) {return Ok(body)}
    if links.is_empty()||!links.is_subset(&verified)||links.iter().any(|url|seen.contains(url)) {return Ok(None)}
    Ok(Some(sanitize_job_watch_result(raw)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::models::MoveGoalInput;

    fn offer(employer: &str, title: &str, blurb: &str, remote: Option<&str>) -> JobOfferCandidate {
        JobOfferCandidate {
            title: title.into(),
            employer: employer.into(),
            why_fit: "Rôle aligné.".into(),
            remote_note: remote.map(str::to_string),
            link: Some("https://example.com/job".into()),
            location: Some("Île-de-France".into()),
            blurb: blurb.into(),
        }
    }

    #[test]
    fn rejects_esn_and_staffing_accepts_final_client() {
        let c = JobWatchCriteria::default();
        assert!(!accepts_offer(
            &c,
            &offer("Capgemini", "Architecte Cloud", "Mission ESN en régie", None)
        ));
        assert!(!accepts_offer(
            &c,
            &offer("Alten", "Tech Lead", "SSII — prestation", None)
        ));
        assert!(!accepts_offer(
            &c,
            &offer("Malt", "Architecte IA", "marketplace freelance", None)
        ));
        assert!(accepts_offer(
            &c,
            &offer("Veolia", "Architecte solution", "CDI client final", Some("hybride"))
        ));
        assert!(accepts_offer(
            &c,
            &offer("GRDF", "Architecte Cloud", "équipe produit interne", Some("100% remote"))
        ));
        assert!(accepts_offer(
            &c,
            &offer("Sanofi", "Tech Lead", "CDI", None)
        ));
        assert!(accepts_offer(
            &c,
            &offer("BPCE", "Architecte IA", "groupe bancaire", None)
        ));
    }

    #[test]
    fn remote_is_plus_not_hard_filter() {
        let c = JobWatchCriteria::default();
        let onsite = offer("Veolia", "Architecte Cloud", "présentiel Paris", None);
        let remote = offer(
            "GRDF",
            "Architecte Cloud",
            "télétravail complet",
            Some("100 % remote"),
        );
        assert!(accepts_offer(&c, &onsite));
        assert!(accepts_offer(&c, &remote));
        let ranked = filter_and_rank(&c, vec![onsite.clone(), remote.clone()]);
        assert_eq!(ranked[0].employer, "GRDF");
        assert!(remote_boost(&remote) > remote_boost(&onsite));
    }

    #[test]
    fn suggestion_format_includes_ask_and_excludes_meta() {
        let c = JobWatchCriteria::default();
        let offers = filter_and_rank(
            &c,
            vec![
                offer(
                    "Veolia",
                    "Architecte solution",
                    "CDI",
                    Some("100 % remote"),
                ),
                offer("Capgemini", "Architecte", "ESN", None),
            ],
        );
        assert_eq!(offers.len(), 1);
        let text = format_offers_suggestion(&offers, true);
        assert!(text.contains("Veolia"));
        assert!(text.contains("client final"));
        assert!(text.contains("100 % remote") || text.contains("**100 % remote"));
        assert!(text.contains("Tu veux que je prépare le CV / compare le package ?"));
        assert!(!text.contains("Capgemini"));
        assert!(!text.contains("tip budget"));
        assert!(!text.contains("signal.txt"));
        assert!(!text.contains("DOT_"));
    }

    #[test]
    fn empty_offers_are_honest_without_cv_or_confirm_meta() {
        let text = format_offers_suggestion(&[], true);
        assert!(text.contains("Rien de solide") || text.contains("rien de solide"));
        assert!(!text.contains("prépare le CV"));
        assert!(!text.contains("plus besoin de confirmer"));
        assert!(!text.contains("j’ai relancé"));
        let awkward = "**Veille offres — client final**\n\nJ’ai relancé la recherche toute seule (ta veille est déjà active — plus besoin de confirmer pour lancer).\n\nPour l’instant, je n’ai pas trouvé d’offre fiable côté **client final**.\n\nTu veux que je prépare le CV / compare le package ?";
        let cleaned = sanitize_job_watch_result(awkward);
        assert!(cleaned.contains("Rien de solide") || cleaned.contains("rien de solide"));
        assert!(!cleaned.to_ascii_lowercase().contains("prépare le cv"));
        assert!(!cleaned.to_ascii_lowercase().contains("relanc"));
        assert!(!cleaned.to_ascii_lowercase().contains("confirmer"));
    }

    #[test]
    fn detects_job_watch_goal_text() {
        assert!(is_job_watch_text(
            "Veille offres — client final",
            "Surveiller architecte cloud Île-de-France"
        ));
        assert!(is_job_watch_text(
            "Career",
            "job watch client final pas d'ESN"
        ));
        assert!(!is_job_watch_text(
            "Surveiller signal.txt",
            "Signale chaque changement du fichier"
        ));
    }

    #[test]
    fn autonomous_research_when_watch_enabled_even_under_suggest() {
        let sources = vec![MoveSource {
            id: SOURCE_ID.into(),
            kind: "job_watch".into(),
            title: "Veille".into(),
            detail: "criteria".into(),
            project_id: None,
            conversation_id: None,
        }];
        assert!(allows_autonomous_research(true, "suggest", &sources));
        assert!(allows_autonomous_research(true, "prepare", &sources));
        assert!(!allows_autonomous_research(false, "suggest", &sources));
        assert!(allows_autonomous_research(false, "prepare", &sources));
        let other = vec![MoveSource {
            id: "task:x".into(),
            kind: "task".into(),
            title: "t".into(),
            detail: "d".into(),
            project_id: None,
            conversation_id: None,
        }];
        assert!(!allows_autonomous_research(true, "suggest", &other));
    }

    #[test]
    fn fallback_proposal_executes_not_confirms() {
        let goal = MoveGoal {
            id: "g1".into(),
            input: MoveGoalInput {
                title: DEFAULT_GOAL_TITLE.into(),
                instruction: JobWatchCriteria::default().default_instruction(),
                project_id: None,
                enabled: true,
            },
            created_at: "now".into(),
        };
        let tip = fallback_job_watch_proposal(&goal);
        assert!(tip.confidence >= 0.9);
        assert!(!tip.summary.to_lowercase().contains("si tu veux"));
        assert!(tip.action_prompt.contains("ne demande pas de confirmer"));
        assert!(tip.summary.contains("veille est active") || tip.summary.contains("cherche"));
    }

    #[test]
    fn criteria_picks_up_salary_hint_without_inventing() {
        let c = criteria_from_instruction(
            "Veille offres tech lead IDF client final, package autour de 85k si déjà noté",
        );
        assert_eq!(c.salary_hint.as_deref(), Some("~85k"));
        let plain = criteria_from_instruction("Veille offres architecte cloud client final");
        assert!(plain.salary_hint.is_none());
    }
}
