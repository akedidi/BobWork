# Audit AgentState · mémoire · parité Agno — Phase 1 (avant implémentation)

**Date :** 2026-09-21  
**Scope :** BobDesktop macOS harness (`src-tauri` + sidecar `resources/ica-agno`)  
**Agno installé :** `3.0.10` (pin `agno>=3.0.0,<4` dans `requirements.txt`)  
**Statut :** audit uniquement — aucune modification de runtime dans cette phase.

---

## 1. Architecture actuelle (observée dans le code)

```text
UI (Composer / ChatView)
    │  agentProvider: bob | ica
    │  icaEndpointKind: ica | ollama | custom  (Model Router partiel)
    ▼
send_message (commands/bob.rs)
    │
    ├─ agent_provider=bob ──► BobService.start_streaming_session
    │                            │  bob run [--resume shell_task_id]
    │                            │  JSONL stream (tokens, tools, usage)
    │                            ▼
    │                         Bob Shell (binaire externe) = boucle agentique opaque
    │
    └─ agent_provider=ica ──► ica_agent::run_agent
                                 │  optional condense_history (LLM summary)
                                 ▼
                              ica_agno::run_session (sidecar Python)
                                 │  Agent.run / Team.run (Agno 3.0.10)
                                 │  tool_request JSON ↔ Rust execute_tool
                                 ▼
                              OpenAIChat(base_url = ICA | Ollama | Custom)
```

**Constats structurants :**

| Couche | État actuel |
|--------|-------------|
| Durable state | SQLite : `conversations`, `messages`, `tasks`, `task_runs`, `artifacts`, `summary` + `bob_context_state` **sur la conversation** |
| Runtime Router | **Absent** — booléen `agent_provider` (`bob` \| `ica`) |
| Model Router | **Partiel** — sous Agno seulement (`ica_endpoint_kind` + `ica_profiles`) |
| AgentState canonique | **Absent** — état fragmenté conversation / task / shell_task_id / plan UI |
| GoalEvaluator | **Absent** — fin = fin de stream / réponse modèle / cancellation |
| ContextBuilder | **Absent** — prompts assemblés ad hoc (Bob) ou summary+prompt (ICA) |
| Memory Hot/Warm/Cold | **Partiel** — messages (cold), `conversations.summary` (warm textuel), persistent_memory optionnelle |

Référence migration ICA→Agno déjà livrée : [`agno-ica-migration.md`](./agno-ica-migration.md) (Agno = seul runtime ICA ; Bob Shell inchangé).

---

## 2. Représentation conversation / tâche

### Conversation (`db.rs` + `ConversationService`)

- Table `conversations` : titre, mode, `summary`, `bob_context_state` (JSON).
- Table `messages` : author user/assistant/system, content, tools_used, artifacts liés.
- `BobContextState` (via `save_context_summary`) : summary borné (~6000 chars), tokens/window dernière mesure, `last_condensed_at`, version.

### Task (`tasks` + `task_runs`)

- Une task a `conversation_id` (nullable, `ON DELETE SET NULL`), `shell_task_id`, state, summary, progress, errors.
- Resume Bob Native : `resume_task_id` → exige `shell_task_id` + `resumable` (`commands/bob.rs`).
- **La conversation reste la vue principale du chat** ; la task est surtout cycle de vie / scheduling / resume Shell, pas un AgentState riche (goal, plan structuré durable, constraints).

### Gap vs cible

Une Task **n’est pas** aujourd’hui une source de vérité agentique indépendante des messages. Reprendre « la même tâche » depuis une autre conversation n’est pas un Task Resolver sur AgentState — c’est au mieux un resume `shell_task_id` Bob, ou une réinjection d’historique + summary ICA.

**Précisions d’audit (DB / tasks) :**

- Chaque `send_message` **crée une nouvelle Task** sauf `resume_task_id` explicite ; la continuité Shell peut quand même traverser plusieurs Task rows via `latest_resumable_shell_task_id(conversation)`.
- Resume explicite (**Phase E**) : `TaskResolver` autorise cross-conversation ; reattach Task/AgentState + injecte continuation (pas de dump transcript source).
- ICA : pas de `--resume` Shell ; `resume_task_id` reprend le ledger + AgentState ; ContextBuilder compose Hot/Warm/AgentState.
- Après kill du host : runs `starting`/`running` sont **failed** (pas de réattache du child Shell).
- Les **workflow packs** ont déjà `workflow_checkpoints` (état durable moteur) — seul sous-système proche d’un AgentState harness ; le chat n’a pas d’équivalent.

---

## 3. Boucle Bob Native (Bob Shell)

| Aspect | Observation |
|--------|-------------|
| Boucle | **Dans le binaire Bob** (`bob run`). Le harness stream JSONL (`BobService`). |
| Continue / termine | Événements session done / erreurs / cancel UI ; `DEFAULT_MAX_TURNS = 100`. |
| Tools | Exécutés par Bob Shell ; permissions/governance côté Bob Work pour Composer. |
| Resume | `--resume <shell_task_id>` — état durable **Bob Shell**, pas AgentState harness. |
| Modes | Modes Bob Shell (agent/plan/ask…) mappés UI ; distincts des modes ICA Ask/Plan/Orchestrator. |
| Subagents | Événements `subagent_*` streamés vers UI. |
| Opaque | Raisonnement / replanning internes **non inspectables** depuis Bob Work. |
| Work-side loop | **Absente** — Work = adapter process + persistence (`BobService`), pas ReAct in-process. |
| Prompt on resume | Si `shell_task_id` resume actif → **pas** d’injection history/summary Work (Shell owns context). |
| Permissions mid-run | Cancel process → patch `.bob/settings.json` → relance `--resume` (pas stdin interactif). |

**Implication :** parité « Boucle Bob » ≠ copie du code Shell. La baseline E2E doit mesurer le **comportement observable** (tools, itérations, completion réelle), pas le CoT privé.

---

## 4. Boucle Agno (runtime ICA)

| Aspect | Observation |
|--------|-------------|
| Version | **Agno 3.0.10** |
| Entrée | `ica_agent::run_agent` → `ica_agno::run_session` → `runtime.py` → `build_runner` |
| Agent | `agno.agent.Agent` + `OpenAIChat` (base_url ICA/Ollama/Custom) |
| Tools | Bridge JSON → Rust `execute_tool` / permissions (même groupes Composer) |
| Modes | Ask / Plan / Orchestrator = factories d’`Agent` (Team désactivé en chat courant) |
| Max turns | `MAX_AGENT_TURNS = 40` côté harness — **envoyé dans le payload mais non lu par Python** ; Agno `tool_call_limit=None` |
| Memory Agno | **Non activée** dans `agents_factory.py` (pas de session DB / memory / compress) |
| Historique messages | **Non passé** comme liste de messages Agno ; seulement summary optionnel + prompt déjà assemblé (`build_prompt_with_history`) |
| `conversation_chat_messages` | Existe mais **dead path** (tests unitaires seulement) |
| Fin | Fin de `Agent.run` (plus de tool_calls) / erreur / cancel / permission kill — **pas de GoalEvaluator** |
| Team | Factory Team présente ; chat courant = **single Agent** (`team_definition` non envoyé par Rust) |

Agno fournit déjà une boucle tool multi-step native. Ce qui manque pour la cible n’est pas « appeler un modèle une fois », c’est **goal control + state durable + context policy** côté Bob Work.

---

## 5. Summarization ~85 % (audit)

### Implémentation

| Fichier | Rôle |
|---------|------|
| `services/bob_context.rs` | Seuil défaut `0.85`, cooldown 45s, estimate `chars/4`, `DEFAULT_CONTEXT_WINDOW=128_000` |
| Settings | `auto_condense_enabled`, `auto_condense_threshold` |
| Bob Native | `maybe_run_native_condense` → `bob run --resume /condense` |
| ICA/Agno | `ica_agent` : si seuil atteint → `condense_history` (chat_completion LLM) → `conversations.summary` puis run Agno |

### Calcul taille / fenêtre

1. Préférence : `last_context_tokens` / `last_context_window` dans `bob_context_state`.
2. Sinon estimate tokens sur summary+messages vs **128k fixe** (pas forcément la fenêtre réelle du modèle Ollama/ICA).
3. Bob Native : usage aussi extrait du JSONL (`contextTokens` / `contextWindow`).
4. ICA : fenêtres modèles via `ica` model windows quand disponibles ; fallback 128k.

### Ce qui est résumé / conservé

- **ICA :** digest = previous summary + jusqu’à 24 messages user/assistant ; prompt « Keep goals, decisions, file paths and open TODOs. Drop raw tool dumps. Max 600 words. » ; summary remplacé (pas d’historique de revisions).
- **Bob Native :** condensation **opaque** dans Shell (`/condense`) ; harness marque `last_condensed_at`.

### Risques identifiés

| Risque | Détail |
|--------|--------|
| Double summarization Agno | Aujourd’hui Agno n’a pas sa memory compaction branchée → risque faible **tant que** on n’active pas memory Agno sans policy Bob. |
| Summary of summary | ICA réinjecte `Previous summary` dans le digest → dérive sur N condensations. |
| **Re-condense chaque tour ICA** | Cooldown forcé à **0** sur le path ICA → une fois ≥ seuil, condensation **à chaque turn**. |
| **Stacking summary + fat prompt** | Après condense, Agno reçoit encore tout `build_prompt_with_history` (mémoires, ~10 msgs tronqués, etc.) **en plus** du summary. |
| Messages jamais pliés | La condensation **ne supprime/ne fold pas** les messages SQLite — seule la summary change. |
| Fenêtre dynamique | Estimate 128k / guess modèle peut **sous/sur-déclencher** vs vrai window Ollama. |
| Tools dans digest | Digest ICA = user/assistant seulement ; tool dumps exclus (bon pour taille, risque de perdre observations). |
| Shell `/condense` opaque | Work ne stocke qu’un timestamp ; le contenu condensé reste **dans** Shell. |
| Slash ICA cassé | `/condense` détecté sur le prompt déjà wrappé → condense manuel ICA peu fiable ; auto-condense OK. |

**Décision policy (cible) :** Bob Work **owns** compaction. Agno memory/session summary = **off** ou read-only projection, jamais une seconde compaction autonome du même transcript.

---

## 6. Matrice de parité (avant modification)

Légende : `✓` présent · `~` partiel · `✗` absent · `?` opaque (Bob Shell)

| Capability | Bob Native | Agno actuel | Gap |
|------------|------------|-------------|-----|
| Multi-step reasoning | ✓/? | ✓ (Agent.run) | Mesurer E2E |
| Tool loop | ✓ | ✓ (bridge) | — |
| Tool observation | ✓ | ✓ | — |
| Replan explicite | ? | ~ (LLM only) | GoalEvaluator + plan state |
| Retry / error recovery | ? | ~ | Budgets + détection loops |
| Goal evaluation | ✗ | ✗ | **GoalEvaluator** |
| State awareness durable | ~ shell_task | ~ summary+msgs | **AgentState** |
| Checkpoints harness | ✗ | ✗ | Checkpoint API |
| Skills / MCP / plugins | ✓ | ✓ (via harness) | — |
| Permissions | ✓ | ✓ | — |
| Sub-agents | ✓ | ~ (Team off chat) | Policy commune |
| Context compaction | ✓ Shell /condense | ✓ harness LLM | Unifier ContextBuilder |
| Cross-conversation resume | ✓ TaskResolver | ✓ via AgentState | — |
| Runtime switch sans perte | ✗ | ✗ | AgentState + checkpoint |
| Loop budget enforceable | ✓ `--max-turns` 100 | ✗ payload ignoré | Brancher `tool_call_limit` / max_turns Python |
| Mid-run checkpoint chat | ✗ (orphan = fail) | ✗ | Checkpoint API (s’inspirer `workflow_checkpoints`) |

**Cible déclarée :** Agno Runtime ≥ Bob Native sur capacités agentiques **essentielles observables**. Bob Native **non retiré** tant que non démontré en E2E réel.

---

## 7. Problèmes / duplications / dette

1. **Deux politiques de condense** (Shell `/condense` vs ICA `condense_history`) sans ContextBuilder commun.
2. **Conversation = quasi source de vérité** pour le contexte ICA ; Task sous-utilisée (1 Task/turn par défaut).
3. **Pas de séparation Runtime Router / Model Router** formelle (provider mélangé à `agent_provider=ica`).
4. **Pas de GoalEvaluator** → risque de false completion (exigence §21–§23).
5. **Persistent memory / cross-conversation search** existent mais ne sont pas une Warm Memory retrieval budgétée ni un resume de Task.
6. **Agno Team** documenté puis désactivé en chat — subagent parity incomplète ; `subagents_enabled` inutilisé par la factory.
7. **Estimate token** naïf (`chars/4`) et window défaut 128k ; ICA sans cooldown.
8. **`max_turns` Rust → Python non branché** ; pas de `tool_call_limit` Agno.
9. **Identité ambiguë** : continuité Shell via `shell_task_id` d’une *autre* Task row que le turn courant.
10. **Deux philosophies checkpoint** : workflows packs vs chat (pointer Shell / rebuild ICA).

---

## 8. Architecture cible (conceptuelle — réutiliser l’existant)

```text
Bob Work Harness
├── AgentStateStore (SQLite évolutif ; pas Agno DB)
├── Memory (Hot / Warm / Cold) + MemoryRetriever
├── ContextBuilder (budget + model window)
├── GoalControl / GoalEvaluator
├── RuntimeRouter → BobNativeRuntime | AgnoRuntime
└── ModelRouter → ICA | Ollama | Custom | …
```

Principes non négociables (§45) : harness owns durable state, memory policy, context, permissions, task lifecycle. Runtimes reason/act/observe. Providers infer only.

Éviter BobState ↔ AgnoState synchronisés. Préférer projection + events + StateReducer.

---

## 9. Plan de migration incrémental

| Phase | Contenu | Risque |
|-------|---------|--------|
| **A** | Characterization tests (condense, resume, modes, tool bridge) **sans** changer le comportement | Bas |
| **B** | Introduire `AgentState` + store SQLite minimal (goal, plan, status, artifact refs) en parallèle des messages — dual-write | Moyen |
| **C** | `ContextBuilder` v1 : budgets configurables ; 85 % devient **safety net** derrière retrieval/summary existant | Moyen |
| **D** | `GoalEvaluator` v1 (heuristiques déterministes + structured plan) branché post-run Agno puis Bob observables | Moyen |
| **E** | TaskResolver cross-conversation (resume Task X sans dump Conversation A) — **livré** | Moyen |
| **F** | RuntimeRouter trait + adapters ; checkpoint avant switch — **livré** | Élevé |
| **G** | Benchmarks Bob vs Agno + E2E réels ICA/Ollama/switch — **exécuté (ICA+router PASS ; Bob NOT_TESTED auth)** | — |
| **H** | Ne retirer Bob Native **que** si matrice E2E PASS | — |

**Ne pas faire en premier :** réécriture massive, activer memory Agno, supprimer `/condense` ou `condense_history`.

---

## 10. Ordre suivant (après validation humaine)

1. Characterization tests (phase A).  
2. Implémentation B→C sur branches petites.  
3. E2E réels documentés PASS/FAIL/NOT TESTED (jamais PASS sans exécution).

---

## 11. Phase A — tests de caractérisation

Verrouillent le comportement **actuel** (extraction de constantes déjà utilisées, pas de changement fonctionnel) :

| Contrat | Test | Fichier |
|---------|------|---------|
| Resume Task = même conversation | `resume_requires_same_conversation` | `services/agent_state_contracts.rs` |
| ICA cooldown = 0 | `ica_path_has_zero_cooldown_so_threshold_alone_triggers` | idem |
| Bob Shell cooldown = 45s | `bob_shell_cooldown_remains_45s` | idem |
| Payload `max_turns` présent | `run_payload_includes_max_turns_for_sidecar` | `services/ica_agent.rs` |
| Agno ignore `max_turns` / `tool_call_limit=None` | `test_characterization_max_turns_does_not_set_tool_call_limit` | `ica-agno/tests/test_characterization_contracts.py` |
| Memory/compress Agno off | `test_characterization_agno_memory_and_compression_remain_off` | idem |

---

## 12. Phase B — AgentState + dual-write SQLite (livré)

**Statut :** implémenté. Les messages/tasks restent le chemin chat live ; `agent_states` est écrit en parallèle (non bloquant).

| Élément | Détail |
|---------|--------|
| Migration | `027` — tables `agent_states` (1 row / task) + `agent_state_checkpoints` |
| Modèle | `models/agent_state.rs` — Identity / Goal / Execution / Plan / Observations / Artifacts (refs) / Context / Permissions |
| Store | `services/agent_state.rs` — `begin_run`, `finish_run`, `checkpoint` |
| Dual-write start | `commands/bob.rs::send_message` après `start_run` |
| Dual-write end | `lib.rs` listener `bob-session-done` + `stop_task` |
| Runtime labels | `agno` + (`ica`\|`ollama`\|`custom`) ou `bob_shell` + `bob` |
| Lecture UI / ContextBuilder | **Pas encore** — Phase C+ |

**Hors scope Phase B :** GoalEvaluator, ContextBuilder, TaskResolver cross-conversation, RuntimeRouter.

---

## 13. Phase C — ContextBuilder v1 (livré)

**Statut :** implémenté. Le seuil ~85 % devient un **safety net** après budgets Hot/Warm/AgentState.

| Élément | Détail |
|---------|--------|
| Module | `services/context_builder.rs` |
| Budgets (settings) | `context_hot_budget_tokens` (6k), `context_memory_budget_tokens` (3k), `context_agent_state_budget_tokens` (1.5k), `context_reserve_completion_tokens` (4k) |
| Safety net | `auto_condense_threshold` (défaut 0.85) — compaction seulement si composition budgetée encore ≥ seuil |
| ICA | `ica_agent` compose via ContextBuilder ; plus de stacking summary + historique fat ; cooldown ICA **45s** (était 0) |
| Bob path prompt | ICA : `build_prompt_with_history` sans history/summary (ContextBuilder les réinjecte budgetés) |
| Bob Shell /condense | Inchangé comme safety net Shell-owned |

**Hors scope Phase C :** GoalEvaluator, TaskResolver, UI réglages budgets (persistés API-ready).

---

## 14. Phase D — GoalEvaluator v1 (livré)

**Statut :** implémenté. Heuristiques déterministes + plan structuré ; pas de reloop automatique encore.

| Élément | Détail |
|---------|--------|
| Module | `services/goal_evaluator.rs` |
| Verdicts | `complete` / `incomplete` / `replan` / `retry` / `blocked` / `failed` |
| Agno | Post-`run_session` : todos harness → evaluate → `AgentStateStore::apply_goal_evaluation` |
| Bob (+ Agno via session-done) | `plan_activities` + file_changes + success/error → même evaluator |
| Anti false-completion | Objectif multi-étapes sans plan → `incomplete` même si stream OK |
| Task row UI | Inchangée (success stream) ; AgentState porte le verdict goal |

**Hors scope Phase D :** reloop CONTINUE/REPLAN automatique, TaskResolver cross-conversation.

---

## 15. Phase E — TaskResolver cross-conversation (livré)

**Statut :** implémenté. Une Task peut reprendre depuis une autre conversation via AgentState ; pas de dump du transcript source.

| Élément | Détail |
|---------|--------|
| Module | `services/task_resolver.rs` |
| Contrat | `TASK_RESOLVER_CROSS_CONVERSATION_ACTIVE` / `resume_allows_cross_conversation()` |
| `send_message` | Plus de rejet « tâche ≠ conversation » ; resolve → reattach → continuation block |
| Reattach | `tasks.conversation_id` + `agent_states.conversation_id` → conversation cible |
| Contexte injecté | AgentState projection + pending/completed steps + warm summary source (borné) |
| Interdit | Dump messages Conversation A dans Conversation B |
| Bob Shell | `--resume shell_task_id` inchangé ; continuation Bob Work en plus |
| ICA / Agno | Historique cible vide + continuation AgentState (ContextBuilder) |
| Garde-fous | Refuse resume si Task encore `starting`/`running`/`queued` |

**Hors scope Phase E :** UI « continuer dans une nouvelle conversation », resolve NL automatique, RuntimeRouter.

---

## 16. Phase F — RuntimeRouter (livré)

**Statut :** implémenté. Sélection Bob Shell vs Agno + checkpoint AgentState avant switch.

| Élément | Détail |
|---------|--------|
| Module | `services/runtime_router.rs` |
| Contrat | `RUNTIME_ROUTER_ACTIVE` |
| Resolve | `agent_provider=bob` → `bob_shell` ; `agent_provider=ica` → `agno` |
| `prepare_run` | Si `current_runtime` ≠ cible → `checkpoint(runtime_switch_…)` |
| `send_message` | prepare_run avant dual-write ; note de switch injectée dans le prompt |
| Dispatch | `BobService.start_streaming_session` route via `RuntimeRouter::resolve` |
| Shell resume | Uniquement si runtime = `bob_shell` |

**Hors scope Phase F :** switch UI one-click, ModelRouter complet, retrait Bob Native.

---

## 17. Phase G — Bob vs ICA/Agno parity (exécuté)

**Statut :** rejoué le 2026-09-21 après fix du harness AX. Résultats dans [`bob-vs-ica-parity-results.md`](bob-vs-ica-parity-results.md). Script : `apps/macos/scripts/run-bob-vs-ica-parity.sh`.

| Lane | Résultat | Détail |
|------|----------|--------|
| RuntimeRouter switch checkpoint | **PASS** | Unit test `prepare_run_checkpoints_when_switching_from_bob_shell_to_agno` |
| Bob Shell CLI (`bob run`) | **NOT_TESTED** | Preflight Keychain/env ≠ auth UI (vault / SSO Bob Shell) — pas besoin de « refresh » si Bob marche dans l’app |
| Bob Shell UI (AX) | **NOT_TESTED** | Même blocage auth Bob API |
| ICA / Agno UI + Ollama (AX) | **PASS** | Prompt persisté SQLite + réponse assistant (Ollama `qwen3:0.6b`) |

**Fixes harness :** typage AX caractère-par-caractère (paste ne mettait pas à jour React) ; forcer profil `ollama` ; 401 → NOT_TESTED au lieu de FAIL.

**Verdict Phase G :** ICA+router PASS, Bob Shell bloqué auth → **ne pas** démarrer Phase H (garder Bob Native jusqu’à credentials Bob valides).

**Hors scope Phase G :** pack plugins 10 prompts (déjà dans `ica-plugin-validation-*`), switch runtime mid-task E2E UI.

---

## Annexes — sources d’audit approfondi

Audits parallèles (code only) fusionnés dans ce document :

- [Audit Bob Shell](c5ed9ae1-6646-4258-b9ab-b3c08f2ef11d) — boucle native / adapter
- [Audit Agno ICA](d9059a1b-1bef-4041-a70f-a5ab02470b10) — sidecar 3.0.10 / bridge / gaps max_turns
- [Audit summarization 85 %](0bdad033-7a17-4192-9b5a-1bd2b6a5d5b7) — condense / stacking / cooldown
- [Audit tasks / DB](8c40c30d-0288-4716-8f1c-dc11fa8b24b9) — conversation vs task / resume / workspaces

---

## Références code (ancres)

- `services/runtime_router.rs` — Phase F Bob Shell vs Agno + checkpoint  
- `services/task_resolver.rs` — Phase E cross-conversation resume  
- `services/bob_context.rs` — seuil 85 %, estimate, cooldown  
- `services/agent_state_contracts.rs` — contrats Phase A–F  
- `commands/bob.rs` — `maybe_run_native_condense`, `send_message`, resume  
- `services/ica_agent.rs` — `condense_history`, `MAX_AGENT_TURNS`, run Agno  
- `resources/ica-agno/` — Agno 3.0.10 sidecar  
- `db.rs` — schéma conversations/tasks/messages/agent_states  
- `docs/agno-ica-migration.md` — état Agno-only pour ICA  
- `docs/bob-vs-ica-parity-results.md` — Phase G résultats  
- `apps/macos/scripts/run-bob-vs-ica-parity.sh` — Phase G harness  

