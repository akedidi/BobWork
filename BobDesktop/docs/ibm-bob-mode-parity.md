# Fidélité des modes à IBM Bob

Audit et corrections du 2 novembre 2026, dans Bob Work desktop et mobile.

## Références vérifiées

Les contrats proviennent du code des applications installées, ainsi que des définitions Agent, Plan et Ask fournies dans la demande.

| Référence | Version | Fichier inspecté | SHA-256 |
| --- | --- | --- | --- |
| Extension IBM Bob | `bob-code` 2.3.0 | `/Applications/IBM Bob.app/Contents/Resources/app/extensions/bob-code/dist/extension.js` | `0253b64a0ecb4bd99d72e3544dc67df96923024a7a3c2ef01f41c1b87dc1fd85` |
| IBM Bob Shell | `bobshell` 2.0.7 | `/Users/anis/.local/lib/node_modules/bobshell/dist/bob.js` | `ac670ed284041308e35dd9df9b1e00315ba527ec52a137f945987dcd83494918` |

Les deux références définissent Agent, Ask et Plan. Elles ne définissent pas de mode natif Orchestrator. Bob Work conserve son adaptation Orchestrator : correspondance vers **Agent** avec Bob Shell, coordination d’agents spécialisés avec Agno. Cette dernière n’est donc pas une reproduction exacte d’un mode IBM Bob.

## Contrats et corrections

| Mode | Contrat IBM Bob constaté | Écarts avant correction | Comportement corrigé |
| --- | --- | --- | --- |
| Ask | Lecture, recherche, explications ; aucune modification ni commande ; seul sous-agent `explore`. Questions produit : `search_ibm_docs(library_name: "bob")` avant réponse, aucune réponse de mémoire sans résultat. | Commandes prétendument en lecture seule autorisées ; permissions affichées trop larges ; documentation non exposée au modèle ; équipes importées capables de remplacer le mode. | Commandes, écritures, todos et changement de mode refusés. Explore seul et limité à la lecture/recherche de fichiers. Outil de documentation exposé avec signalement explicite de son indisponibilité. |
| Plan | Chargement initial de `create-plan`, clarification, recherche, confirmation du design, document de plan, revue utilisateur ; éditions limitées aux fichiers `.md` et `.txt` ; seul sous-agent `explore` ; aucun outil Execute. | Plan exécutait une feuille de route figée, pouvait modifier du code et exécuter des commandes ; absence du workflow obligatoire. | Chargement de `use_skill(skill_name: "create-plan")` avant le modèle. Écriture limitée aux `.md`/`.txt`, contrôlée avant toute demande de permission et après résolution du chemin. Aucun shell ; le plan peut évoluer pendant la recherche. Les étapes futures restent en attente à la fin de la proposition. |
| Agent / Orchestrator | Agent peut écrire, modifier, refactorer et tester ; tous sous-agents autorisés ; progression des todos selon la règle fournie. | Le nom Orchestrator pouvait laisser supposer un mode natif IBM ; Auto envoyait aussi les demandes d’implémentation vers Plan. | Correspondance Shell vers Agent conservée et distinction documentée. Équipes Agno conservées. Instruction de progression des todos ajoutée. Auto choisit Orchestrator pour l’implémentation et Plan pour une demande de planification. |

Groupes natifs Ask : `read, browser, mcp, skill, subagent`.

Groupes natifs Plan : `read, edit, browser, mcp, skill, todo, subagent, mode` ; le groupe Edit ne permet que les documents `.md` et `.txt`.

### Protections communes

- Les permissions desktop et mobile suivent le mode sélectionné. L’envoi d’une tâche filtre les permissions sans effacer les préférences globales des autres modes.
- Les schémas d’outils Agno et le dispatch Rust appliquent les restrictions ; le sidecar Python filtre également les outils et ignore les équipes d’implémentation importées dans Ask et Plan.
- Les MCP de ces modes doivent être déclarés en lecture seule. Les effets d’écriture ou inconnus sont refusés, sur les chemins MCP générique et natif.
- Les hooks exécutables des plugins sont désactivés dans Ask et Plan. Les agents importés ne contournent pas ces restrictions.
- Un lien symbolique `.md` pointant vers un fichier d’implémentation est refusé en Plan.
- La fin d’une proposition de plan ne lance pas de réparation automatique des livrables d’implémentation et ne coche pas les étapes futures. Le moteur, la persistance et la carte de plan desktop conservent ces états. Les événements portent le mode réellement exécuté, y compris après sélection Auto.

Le workflow natif `create-plan` est embarqué dans `apps/macos/src-tauri/resources/modes/create-plan.md`. Ses six étapes sont conservées, avec une annexe qui décrit les adaptations du transport Agno.

## Limites explicites de fidélité

1. **Documentation IBM avec Agno** : l’outil recherche un connecteur MCP réellement configuré, nommé `search_ibm_docs` et déclaré en lecture seule. Aucun service IBM de documentation n’a été connecté par cette correction. Sans connecteur, le résultat indique qu’aucune documentation n’est disponible et interdit la réponse de mémoire. L’accès en ligne à cette documentation n’a pas été testé.
2. **Changement de mode** : la sélection manuelle existe dans IBM Bob et dans Bob Work avec Agno ; ce parcours utilisateur est cohérent. La différence porte uniquement sur l’outil `switch_mode`, qui n’est pas exposé au modèle Agno. Après revue du plan, Bob recommande une sélection manuelle d’Agent/Orchestrator. L’approbation d’un plan ne débloque pas les outils d’implémentation dans Plan.
3. **Transport du workflow** : les questions sont posées dans le chat lorsque `ask_followup_question` est indisponible ; Explore passe par un membre d’équipe Agno. Sans autorisation de sous-agents, la recherche utilise directement les outils de lecture.
4. **Orchestrator** : la coordination Agno, ses spécialistes et son vérificateur restent propres à Bob Work. La correspondance native attestée concerne Agent avec Bob Shell.

## Validation

### Tests ciblés

- Desktop : **122 tests réussis**, 7 fichiers Vitest, couvrant modes, permissions, Composer, file d’attente et affichage du plan ; `pnpm typecheck` réussi.
- Mobile : **8 tests réussis**, dont l’identité des groupes de modes desktop/mobile.
- Sidecar Python : **60 tests réussis**, notamment Ask/Plan, Explore seul, sous-agents désactivés et équipes importées incompatibles. Exécution avec Python 3.12 et les dépendances de `requirements.txt` et `requirements-dev.txt`, sans prétendre valider tout `requirements.lock`.
- Rust : **82 tests réussis** — harness `ica_agent` (50), transport `ica_agno` (3), évaluation de fin de tâche (12), routage (6), permissions (9), contrats Shell et événements de fin (2). La compilation des tests en profil release a réussi.

Total : **272 tests ciblés réussis**. `git diff --check` ne signale aucune erreur d’espacement.

Commandes frontend :

```sh
# Depuis BobDesktop/apps/macos
pnpm exec vitest run src/lib/taskPermissions.test.ts src/lib/agnoModes.test.ts src/lib/executionPlan.test.ts src/views/SettingsTabs/ModesSettingsTab.test.tsx src/components/Composer/Composer.test.tsx src/views/ChatView.queue.test.tsx src/views/ChatView.thinking.test.tsx
pnpm typecheck

# Depuis BobMobile
node --experimental-strip-types --test src/taskPermissions.test.mjs
npx tsc --noEmit
```

Commandes Rust (depuis `BobDesktop/apps/macos/src-tauri`) :

```sh
cargo test --release --lib services::ica_agent::tests
cargo test --release --lib services::ica_agno::tests
cargo test --release --lib services::goal_evaluator::tests
cargo test --release --lib services::runtime_router::tests
cargo test --release --lib services::permission_governance::tests
cargo test --release --lib services::bob::mode_contract_tests
```

Sidecar (depuis `apps/macos/src-tauri/resources/ica-agno`) :

```sh
env -u PYTHONPATH /tmp/bob-mode-test-venv/bin/python3 -m pytest
```

### Échecs hors du périmètre modifié

- La suite frontend complète exécutée pendant l’audit a obtenu **585 réussites et 1 échec** dans le fichier inchangé `apps/macos/src/views/PluginsView.test.tsx:585` : champ « Rechercher un composant… » introuvable. Cette suite complète précédait les derniers tests ajoutés ; elle n’a pas été relancée après les corrections finales.
- La vérification TypeScript mobile reste bloquée par deux diagnostics dans le fichier partagé inchangé `packages/chat-display/src/normalizeAssistantMarkdown.ts:183:46` : `TS18047` et `TS2532` (valeur `closing` potentiellement nulle/non définie). Aucun diagnostic ne vise les fichiers mobile modifiés.

## Portée de la livraison

Les sources et les tests de Bob Work ont été corrigés. Les applications desktop et mobile installées n’ont pas été reconstruites, installées ou redémarrées. Les vérifications sont déterministes et locales ; aucune session LLM réelle de bout en bout, aucun appel de documentation IBM en production et aucun test sur appareil mobile n’ont été réalisés.
