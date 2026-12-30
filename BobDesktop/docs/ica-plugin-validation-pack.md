# ICA plugin / skill validation pack

All prompts below must run with **ICA · Orchestrator** (edits + MCP + shell).
Do **not** use Ask (read-only) or Plan (no shell / incomplete delivery).

Composer checklist before each run:
- Provider: **ICA**
- Mode: **Orchestrator**
- Permissions: `read`, `edit`, `execute`, `mcp`, `skill`, `todo` auto-approved
- Chrome: enabled in Settings for prompt 7

| # | Focus | Mentions | Expected artifacts |
|---|--------|----------|-------------------|
| 1 | Visualize | `@plugin:visualize` | `chart-test.html` + in-chat preview |
| 2 | Analytics + Visualize | `@plugin:data-analytics` `@plugin:visualize` | insights + `analytics-test.html` preview |
| 3 | Cloud architect | `@plugin:cloud-architect` | professional Azure SVG in workspace |
| 4 | Designer | `@plugin:ibm-agentic-designer` | HTML preview + `notes-app-test.sketch` |
| 5 | PowerPoint | `@plugin:bob-work-microsoft-powerpoint` | `pitch-ia-test.pptx` (5 slides) |
| 6 | Word | `@plugin:bob-work-microsoft-word` | `brief-produit-test.docx` |
| 7 | Chrome | `@plugin:bob-work-chrome-control` | example.com title/URL + 3 bullets |
| 8 | Plugin creator | `@skill:plugin-creator` | `canva-design-test-v2` packaged, no overwrite |
| 9 | Skill import | `@skill:skill-creator` | `file-organizer-test-v2` path |
| 10 | Skill design | `@skill:skill-creator` | `learning-path-test-v2` path |

## Prompts (copy as-is)

### 1. Visualize
```
@plugin:visualize Crée un fichier HTML autonome chart-test.html avec un graphique ECharts en barres (revenus Jan–Juin fictifs). Preview dans la conversation, sans Chrome. Réponds brièvement.
```

### 2. Data analytics + Visualize
```
@plugin:data-analytics @plugin:visualize Analyse ces 6 mois de ventes fictives (Jan 42k, Fév 51k, Mar 48k, Avr 61k, Mai 55k, Juin 70k) : tendance, 3 insights, et génère un chart HTML analytics-test.html via Visualize (ECharts). Preview dans la conversation, sans Chrome. Réponds brièvement.
```

### 3. Cloud architect
```
@plugin:cloud-architect Dessine une architecture Azure simple : front web → API → AKS → Postgres. Livre un diagramme SVG professionnel dans le workspace. Réponds brièvement.
```

### 4. Designer
```
@plugin:ibm-agentic-designer Crée une maquette mobile d’une app de notes (liste + détail). Preview HTML dans la conversation et exporte aussi un fichier notes-app-test.sketch. Réponds brièvement.
```

### 5. PowerPoint
```
@plugin:bob-work-microsoft-powerpoint Crée une présentation pitch-ia-test.pptx de 5 slides sur « IA agentique en entreprise » (titre, problème, solution, bénéfices, next steps). Réponds brièvement.
```

### 6. Word
```
@plugin:bob-work-microsoft-word Rédige un brief d’une page brief-produit-test.docx pour une app de suivi de tâches (contexte, objectifs, utilisateurs, critères de succès). Réponds brièvement.
```

### 7. Chrome
```
@plugin:bob-work-chrome-control Ouvre https://example.com dans Chrome, confirme l’onglet actif (titre + URL), et résume en 3 puces. Réponds brièvement.
```

### 8. Plugin canvas
```
@skill:plugin-creator Crée un plugin canva-design-test-v2 qui reprend le skill de https://github.com/ComposioHQ/awesome-claude-skills/tree/master/canvas-design ainsi que les fonts du dépôt. Packaging Bob Work, sans interview longue. N’écrase pas un plugin existant. Réponds brièvement quand c’est prêt.
```

### 9. Skill file-organizer
```
@skill:skill-creator Crée le skill file-organizer-test-v2 à partir de https://github.com/ComposioHQ/awesome-claude-skills/blob/master/file-organizer/SKILL.md. N’écrase aucun skill existant. Réponds brièvement avec le chemin.
```

### 10. Skill learning-path
```
@skill:skill-creator Crée le skill learning-path-test-v2 qui conçoit des parcours d’apprentissage personnalisés et progressifs (objectif, niveau, contraintes, temps, exercices, critères de validation, ressources vérifiées, jamais de liens inventés). N’écrase aucun skill existant. Réponds brièvement avec le chemin.
```

## Pass / fail notes

Record for each run: conversation id, title auto-generated?, tools called (MCP/skill), artifact path, errors (`sans sortie`, permission, Chrome off).
