# Intégrations sur le téléphone

Dans l’espace **Cet iPhone**, ouvrir **Menu → Intégrations** ou **Réglages → Intégrations**. L’écran reprend quatre rubriques de Bob Desktop, adaptées à la navigation tactile : **Tout, API, MCP, DB**.

- **Tout** affiche les connexions existantes et tous les services disponibles. Chaque ligne ouvre directement son formulaire.
- **API** contient les API configurées et permet d’ajouter REST, GraphQL, webhook ou un service préconfiguré.
- **MCP** gère les serveurs distants.
- **DB** présente les connexions enregistrées puis un formulaire unique : nom, liste déroulante Type de DB, adresse et accès adaptés. Il n’y a plus de cartes séparées pour choisir le fournisseur. La liste propose les transports mobiles pris en charge : Supabase, PostgREST, Turso/libSQL et Neon.

La rubrique Intégrations ne présente ni import/export de skills, ni recherche d’extensions, ni redirection vers le Desktop. Ces fonctions de bibliothèque restent dans **Skills**. Les passages entre Skills et Intégrations restent dans une seule présentation native pour éviter les conflits de fenêtres sur iOS.

Les API et services ouvrent directement leur formulaire. Pour les bases, ouvrir **DB** : le formulaire est déjà affiché, comme dans Bob Desktop. Choisir le **Type de DB** dans la liste déroulante du formulaire ; les champs changent sur place. Le nom reste visible et prérempli. Les saisies de chaque type sont restaurées lorsqu’on le sélectionne à nouveau avant l’enregistrement. Aucun accès enregistré n’est réutilisé pour un autre type de DB : il faut renseigner ses nouveaux accès. Les paramètres des pilotes TCP du Desktop ne sont pas affichés pour les transports HTTPS mobiles.

Les réglages avancés gardent la description, les en-têtes, les paramètres d’action et l’authentification détaillée. Pour les API, MCP et PostgREST, la clé est facultative ; la saisir utilise automatiquement Bearer, sauf choix explicite différent dans les réglages avancés. Les autres services gardent leur configuration habituelle.

**Connecter** vérifie puis enregistre la nouvelle connexion. Une adresse seulement joignable reste distincte d’une connexion vérifiée. Si la vérification échoue, l’utilisateur peut choisir explicitement Enregistrer sans validation. Pour une connexion existante, **Enregistrer** conserve les modifications et **Tester** lance un nouveau contrôle. Une modification des accès ou de la configuration technique invalide l’ancien contrôle ; un simple renommage le conserve.

Les cartes de connexion permettent de les activer pour Bob, les tester ou ouvrir leurs réglages. La suppression demande confirmation et ne supprime aucune donnée dans le service. Les derniers états sont conservés après relance : configurée, vérifiée, adresse joignable ou à vérifier.

| Modèle | Configuration et fonctionnement |
| --- | --- |
| API REST | Adresse HTTPS, méthode GET/POST/PUT/PATCH/DELETE, schéma des paramètres et authentification facultative. |
| GraphQL | Adresse HTTPS ; corps contenant `query` et éventuellement `variables`. POST, donc mode Agent. |
| Webhook | Adresse HTTPS ; corps JSON `event` et `data` pour des automatisations comme n8n ou Make. POST par défaut. |
| GitHub API | Jeton personnel ; l’endpoint initial lit le profil. Adresse et paramètres modifiables pour d’autres actions autorisées. |
| Notion API | Jeton d’intégration et ressources partagées avec cette intégration. L’en-tête de version est préconfiguré. |
| Supabase | URL du projet, normalisée vers `/rest/v1`, et clé API dans le champ sécurisé. Les règles d’accès du serveur continuent de s’appliquer. |
| PostgREST | URL de l’API PostgreSQL, sans authentification, Bearer ou en-tête de clé selon le serveur. |
| Turso / libSQL | URL HTTPS ou `libsql://`/`turso://` et jeton de base. Le transport utilise `/v2/pipeline` et ferme chaque connexion. |
| Neon / PostgreSQL HTTP | Endpoint HTTPS `/sql` et chaîne de connexion PostgreSQL dans le champ sécurisé. L’adresse peut être déduite d’un hôte `.neon.tech`. |
| Serveur MCP HTTPS | URL Streamable HTTP et authentification facultative. Découverte des outils, sessions, pagination et réponses JSON/SSE. |

Les modèles GitHub et Notion utilisent un jeton renseigné par l’utilisateur. Ils ne réalisent pas une connexion OAuth automatique et ne fournissent pas un catalogue complet de toutes les opérations de ces services. L’adresse et le schéma JSON configurent l’action réellement proposée à Bob.

## Utilisation dans une conversation

Ouvrir **+ → Outils** et choisir la connexion. Les adaptateurs de base sont dans **Bases de données** et utilisent `@db:<identifiant>`. Les API utilisent `@api:<identifiant>` et les serveurs MCP `@mcp:<identifiant>`. La sélection reste limitée au message courant ; supprimer la mention retire la connexion du prochain envoi.

Chaque appel demande l’approbation de sa destination et de ses paramètres. Une connexion activée dans la bibliothèque n’est pas automatiquement consultée par Bob.

### Bases de données

- **Lister les tables** exposées et **lire des lignes** avec colonnes, filtres, schéma, tri et limite de 1 à 100 lignes. Ces opérations sont disponibles dans les trois modes.
- **Supabase/PostgREST, mode Agent** : insérer, modifier et supprimer des lignes. Modification et suppression exigent au moins un filtre ; les opérations sans filtre sont refusées par le client.
- **Turso et Neon, mode Agent** : exécuter du SQL libre avec paramètres liés. L’utilisateur voit le SQL et ses paramètres dans la demande d’approbation.

Les lectures SQL sont construites par l’adaptateur avec identifiants contrôlés et valeurs liées. Neon utilise en plus une transaction HTTP déclarée en lecture seule pour ces opérations. Les valeurs ne sont pas concaténées au SQL. Les noms de tables/colonnes pris en charge commencent par une lettre ou un underscore puis contiennent lettres, chiffres, underscores, dollars ou tirets. Les noms atypiques et les requêtes avancées peuvent être traités par le SQL libre en mode Agent.

La découverte des tables PostgREST/Supabase repose sur le document OpenAPI exposé à la racine de l’API. Si le serveur désactive cette découverte, son nom de table peut toujours être indiqué directement à `read_rows` ; le test de découverte peut alors échouer même si la lecture directe est disponible.

## Test et stockage des accès

Le bouton de test découvre les outils MCP ou les tables de la base. Pour une API GET sans paramètre obligatoire, il exécute un GET. Pour une action susceptible d’écrire, il vérifie seulement l’adresse par HEAD et précise que l’action doit ensuite être essayée dans le chat ; il n’exécute pas le webhook ou l’écriture pendant un simple test de connexion.

Les clés et chaînes de connexion sont conservées dans SecureStore, séparément des métadonnées exportables. Elles ne sont pas intégrées aux définitions d’outils ou aux paramètres montrés au modèle. Les en-têtes publics supplémentaires se règlent dans **Réglages avancés** ; les en-têtes d’authentification doivent utiliser le champ sécurisé prévu à cet effet. Les champs de configuration demandent la désactivation de l’autoremplissage. iOS peut néanmoins proposer son propre enregistrement de mot de passe ; il est facultatif et distinct du stockage des clés par Bob Mobile.

Les bibliothèques existantes gardent leurs skills personnels, connecteurs et préférences. Les skills et leurs imports/exports sont gérés dans leur propre écran, séparément des connexions. Les deux skills intégrés restent Skill Creator et Meeting minutes. Les projets, conversations et fichiers sont indépendants de la configuration des intégrations.

## Cadre mobile

Les appels se font directement depuis le téléphone en HTTPS. Aucun Mac connecté n’est requis pour ces transports. Les résultats sélectionnés sont transmis au modèle IBM pour répondre à la demande.

Le téléphone n’embarque pas de pilote TCP PostgreSQL/MySQL/MongoDB/Redis ni de processus MCP local. Pour ces services, utiliser une passerelle HTTPS ou un serveur MCP distant. Les scripts locaux, le transport MCP stdio, OAuth automatique et l’import OpenAPI ne sont pas ajoutés ici.
