# Extensions mobiles et apparence

Le menu et les réglages proposent désormais une entrée **Intégrations** pour les API, bases de données HTTPS et serveurs MCP. Le guide [MOBILE-INTEGRATIONS.md](MOBILE-INTEGRATIONS.md) détaille les dix modèles de connexion et leurs usages.

L’espace **Cet iPhone** inclut seulement **deux skills essentiels**, adaptés aux capacités du téléphone : **Skill Creator** et **Meeting minutes**. Ils sont disponibles dans **+ → Outils → Skills**, `/skills` et `@`. Les 86 skills métier et sous-skills IBM ont été retirés du catalogue et leurs consignes et références ne sont plus embarquées.

**Skill Creator** aide à créer ou améliorer un skill personnel réutilisable. En mode Agent, il peut produire un `SKILL.md` dans les fichiers de la conversation, après validation de l’écriture. Le fichier reste à importer dans **Skills → Importer un fichier**, ou ses consignes peuvent être copiées dans **Créer un skill** ; sa génération ne l’installe pas automatiquement. En modes Question et Plan, il propose le contenu dans le chat.

**Meeting minutes** transforme les notes et transcriptions fournies en compte rendu, décisions et actions, dans la langue de la demande. Il s’appuie sur le texte accessible et ne promet pas de transcription audio ou de génération Office sans outil adapté.

Les consignes et la référence de format de Skill Creator sont embarquées en Markdown. Bob peut lire la référence via `read_skill_resource` uniquement lorsque le skill est sélectionné. Seuls les skills cités sont ajoutés au contexte du prochain envoi.

Dans **Skills**, les skills intégrés peuvent être consultés et activés/désactivés. Le choix reste enregistré après redémarrage. Les bibliothèques anciennes restent lisibles, même si les 87 anciens skills étaient désactivés. Les extensions personnelles, leurs 100 emplacements et les connecteurs existants sont conservés. Les identifiants des 86 skills retirés servent uniquement à éviter leur réapparition lors de la migration. L’export de Skills contient les skills et packs de consignes personnels ; les skills intégrés sont fournis avec l’application.

Le catalogue personnel du Mac et les skills qui nécessitent des outils macOS ne sont pas synchronisés automatiquement. L’espace **Bob Desktop** utilise le catalogue réel du Mac connecté. Les scripts, la navigation et la production de fichiers Office nécessitent leurs outils Desktop ; la présence des consignes mobiles ne fournit pas ces outils. Le téléphone n’exécute pas de programmes macOS.

- **Skill** : consignes importées depuis un `SKILL.md` ou saisies dans l’éditeur.
- **Plugin portable** : consignes, avec possibilité de regrouper plusieurs skills dans un JSON.
- **MCP** : outils de serveurs **Streamable HTTP en HTTPS**, réponses JSON ou SSE, initialisation, session et pagination. Les serveurs stdio et l’ancien transport SSE à deux adresses nécessitent Desktop.
- **API** : action HTTPS avec GET (paramètres de requête), POST, PUT, PATCH ou DELETE (corps JSON). Les paramètres sont décrits par un JSON Schema objet. Authentification sans clé, Bearer ou en-tête personnalisé, avec en-têtes publics supplémentaires. Des modèles GraphQL, webhook, GitHub et Notion sont fournis. OAuth et l’import OpenAPI ne sont pas implémentés.
- **Bases de données** : accès direct par HTTPS à Supabase/PostgREST, Turso/libSQL et Neon/PostgreSQL HTTP. Sélection avec `@db:<identifiant>` ou **+ → Outils → Bases de données**. Les lectures de tables sont disponibles en Question et Plan ; les écritures et le SQL libre nécessitent Agent. Les bases qui utilisent uniquement un protocole natif, comme MySQL, MongoDB ou Redis, peuvent être exposées par une API HTTPS ou un MCP distant. Les connecteurs du Desktop restent visibles dans l’espace distant.

## Sélection dans le prompt

Le menu **+** et la saisie **@** insèrent une mention colorée à la position du curseur, par exemple `@skill:<identifiant>`. Supprimer une mention retire cette capacité du prochain envoi. Seules les extensions activées et citées dans le message courant sont chargées. Les connexions aux bases de données utilisent des mentions `@db:<identifiant>`. Les consignes ne sont pas stockées comme messages système dans l’historique et ne sont pas réinjectées à l’envoi suivant sans sélection.

Les outils natifs restent disponibles selon le mode choisi. Chaque appel API/MCP nécessite une validation ponctuelle de sa destination et de ses paramètres. En modes Question et Plan, les API autres que GET et les outils MCP sans `readOnlyHint: true` ne sont pas proposés. Les adaptateurs de base de données y proposent uniquement leurs opérations de lecture construites par l’application. Cette annotation est déclarée par le serveur, et l’approbation reste nécessaire.

Les clés des connecteurs sont conservées séparément dans SecureStore. Les exports de bibliothèque n’incluent pas ces clés. Les adresses doivent être sans identifiants, fragment ou paramètres de requête ; les paramètres GET se déclarent dans l’action, les secrets dans le champ de clé. Les résultats des connecteurs sont des données externes envoyées au modèle IBM.

## Format portable

La bibliothèque Skills importe les consignes personnelles, sans API ni MCP. Un fichier peut contenir un skill ou un pack, un tableau, ou `{ "version": 1, "extensions": [...] }`. Le champ `id` est régénéré à l’import pour ne pas écraser une extension existante. Exemple :

```json
{
  "kind": "skill",
  "name": "Résumé court",
  "description": "Trois points au maximum",
  "instructions": "Résume fidèlement en trois points. Indique les incertitudes.",
  "enabled": true
}
```

Pour un plugin, utiliser `kind: "plugin"` et `instructions`, éventuellement complétés par `skills: [{ "name": "…", "instructions": "…" }]`. Les archives de plugins, commandes, scripts et ressources relatives ne sont pas exécutés ni importés automatiquement. Un `SKILL.md` qui dépend de ressources ou d’outils locaux doit être adapté ou utilisé via Desktop.

Pour une API, utiliser `kind: "api"`, `endpoint`, `method`, `parameters` et `auth`. Pour MCP, utiliser `kind: "mcp"`, `endpoint` et `auth`. Les secrets doivent être saisis ensuite dans l’application.

La bibliothèque utilise deux révisions alternées dans Documents pour conserver une version récupérable après une écriture interrompue. Les historiques existants et la clé IBM sont inchangés.

## Apparence

Réglages propose **Système / Clair / Sombre** dans les deux espaces. Le choix est conservé dans SecureStore pour chaque variante de l’application. Les écrans, menus, messages Markdown et l’éditeur enrichi se mettent à jour sans remonter le routeur, afin de conserver brouillons et conversations en cours.

## Mise à jour du catalogue intégré

`scripts/sync-builtin-skills.py` génère le catalogue à partir de la liste explicite `resources/mobile-skills/catalog.json` et de ses ressources Markdown locales ; `--check` vérifie leur identité sans modification. Il ne réimporte plus les familles métier Desktop. Les skills personnels de `~/.bob`, les secrets et les exécutables ne sont jamais collectés. Les tests couvrent les anciens états désactivés, les extensions personnelles, le retrait des métiers, le confinement des références et la création d’un fichier de skill importable avec les outils de l’agent.
