# Phase G — Bob vs ICA/Agno parity results

Started: 2026-09-21T21:38:10Z
Prompt: `Crée un fichier phase-g-parity.txt contenant exactement le texte PHASE_G_OK (rien d’autre). Réponds avec le chemin absolu quand c’est fait.`
Work root: `/var/folders/5n/8bqj71ls731721nymrrw18tc0000gn/T/bob-work-phase-g-90216`

| Lane | Result | Notes |
|------|--------|-------|
| Bob Shell CLI (`bob run`) | **NOT_TESTED** | Headless CLI; 401 → NOT_TESTED |
| Bob Shell UI | **NOT_TESTED** | Bob Work AX · Agent runtime Bob |
| ICA / Agno UI (Ollama) | **PASS** | Bob Work AX · forced `ica_endpoint_kind=ollama` |
| RuntimeRouter switch checkpoint | **PASS** | Unit test prepare_run_checkpoints_when_switching_from_bob_shell_to_agno |

## Verdict

ICA UI + router **PASS**; Bob Shell lanes blocked by API auth (NOT_TESTED). **Keep Bob Native** until Bob credentials work.

## Environment

- bob: `2.0.3`
- ollama models: `qwen3:0.6b`
- agent_provider setting: `"ica"`
- ica_endpoint_kind: `"ollama"`
- bob auth preflight: `unauthorized`
