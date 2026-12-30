# Bob Shell 2.2 — transport interactif ACP

## Conversations et automatisations

Les conversations BobWork utilisent `bob acp` lorsque le Shell installé annonce ce serveur. Les tâches planifiées, les appels auxiliaires et les anciennes versions de Shell conservent `bob run`. Une erreur ACP ou un refus de permission ne déclenche pas une seconde exécution en mode headless.

L’adaptateur ouvre un processus par tour : `initialize`, `session/new` ou `session/resume`, `session/set_mode`, puis `session/prompt`. Si le serveur propose seulement `session/load`, son historique rejoué est filtré pour éviter de dupliquer les messages déjà affichés. La réponse à `session/prompt` détermine la fin du tour ; une fermeture de flux sans réponse terminale est une erreur.

## Interface et permissions

Les événements ACP alimentent les composants existants : réponse en streaming, réflexion, outils, plan, consommation, différences de fichiers, mode et catalogue des commandes. Les sorties MCP structurées sont conservées pour les aperçus MCP Apps. Les différences restent aussi disponibles dans l’activité persistée ; le relevé final des fichiers continue à utiliser la comparaison réelle du workspace.

Une demande `session/request_permission` crée une carte native BobWork. **Autoriser une fois** et **Refuser** renvoient la décision à cette demande exacte, sans interrompre ni relancer le modèle et sans créer une autorisation permanente. Les identifiants JSON-RPC numériques et textuels restent distincts. Les permissions d’auto-approbation déjà choisies dans le composeur sont transmises à la politique native.

Un refus ACP concerne l’action proposée. Il ne rend pas toute la conversation non reprenable. Les cartes d’un transport fermé sont clôturées ; celles d’un ancien processus sont écartées lors du chargement des approbations. Dans la base actuelle, leur décision est `denied`, avec `decided_by=acp_transport_closed`, car le schéma ne possède pas de décision `expired`.

Les questions Bob de type `elicitation/create` / `bob/form=followup` utilisent la carte de choix existante, avec une réponse renvoyée dans le tour actif. Les autres formulaires ACP/MCP sont annulés explicitement et signalés dans l’activité ; leur interface générique reste un travail distinct.

Les changements de mode sont envoyés par `session/set_mode` et répercutés dans le composeur et la conversation. Ask/Plan conservent les restrictions natives, et l’adaptateur rejette les demandes incompatibles. Après passage à un mode restrictif, un autre changement de mode demande d’arrêter le tour puis de reprendre dans le mode choisi. Une permission en attente est réévaluée selon le mode courant avant réponse.

## Protections de P1

ACP 2.2 ne propose pas les drapeaux headless `--command-security`, `--sandbox`, `--mode`, `--max-turns` et `--max-cost`. BobWork applique donc `isCommandSecurityEnabled=true`, les limites et la politique d’approbation dans la superposition temporaire de réglages du projet. Les octets d’origine sont restaurés après exécution.

Le contrat de sécurité interactif diffère du mode headless : ACP passe par le flux natif d’approbation pour les actions nécessitant une décision de sécurité ; `bob run --command-security` refuse automatiquement les commandes signalées. Aucun `--auto-approve` global ni permission de contournement de sandbox n’est ajouté par l’adaptateur.

Le choix d’isolation de P1 est conservé. L’enveloppe macOS reste le défaut lorsque Sandbox est activée. Pour le moteur natif, les règles de projet restent appliquées et `BOB_SANDBOX=true` active la sandbox du Shell ; l’enveloppe macOS utilise `BOB_SANDBOX=false` dans son enfant pour éviter l’empilement incompatible. Aucun accès fichiers ou terminal fourni par le client ACP n’est annoncé : les outils du Shell restent soumis à leur politique et à l’isolation sélectionnée.

## Interruption et reprise

Le bouton d’arrêt envoie `session/cancel`, laisse une courte période au Shell pour terminer son annulation, puis termine les processus restants. Pour ACP, la fin de l’arrêt attend aussi la sauvegarde d’historique et la libération du verrou de projet, afin qu’une reprise immédiate ne heurte pas l’ancien tour.

En mode macOS, chaque conversation ACP conserve une copie privée de la base native sous le dossier de données de l’application, dans `bob-acp-history/`. Elle est restaurée dans le prochain HOME temporaire. La copie utilise la sauvegarde SQLite, y compris lorsque le Shell utilise WAL. Les réglages globaux du stockage clé/valeur, les anciennes requêtes d’approbation et les verrous de processus sont retirés de cette copie. Les fichiers de configuration et le coffre utilisateur ne sont pas copiés dans cet historique. La suppression d’une conversation supprime aussi cette copie.

En mode natif ou en accès direct, le Shell conserve son historique dans son HOME habituel. Si un identifiant n’existe pas dans l’historique sélectionné, le mécanisme de récupération de contexte de P1 reste disponible. Un arrêt brutal de l’application peut laisser seulement le dernier point de sauvegarde terminé.

Pour un historique ACP issu d’un HOME isolé, la compaction se fait par `/compact` dans cette session ; le prétraitement headless de compaction n’essaie pas de reprendre cet identifiant dans le HOME hôte.

## Commandes accessibles et lot suivant

Le composeur utilise `available_commands_update` comme catalogue réel. Avant la première session, il propose seulement `/compact` pour un Shell ACP ; les commandes annoncées par la session le remplacent ensuite. `/condense` est reconnu comme alias de `/compact`. Les commandes sont transmises directement à ACP, sans être noyées dans le contexte du prompt. Les chemins de fichiers restent des références de contexte.

Constat avec le paquet officiel **2.2.0**, un projet jetable, MCP désactivé et le modèle IBM authentifié :

| Fonction | Constat | Conséquence pour l’intégration |
| --- | --- | --- |
| Compaction | `compact` annoncé | Commande native utilisable |
| Skills intégrés | `create-skill`, `create-mode`, `configure-hooks`, `configure-mcp`, `build-mcp-server`, `office-insights` annoncés | Catalogue dépendant de la session, des skills et de MCP |
| Revue | `review` absent de ce catalogue par défaut | Revue par demande guidée ou par skill effectivement annoncé ; aucune supposition fondée sur le catalogue du terminal |
| Retour arrière standard | `session/rollback` répond `Method not found` | Ce nom n’est pas une méthode ACP disponible |
| Retour arrière IBM | `_bob/session/undo`, extension IBM v3 | Deux appels réels ont annulé les tours du projet de test et restauré un fichier créé |

Le lot suivant peut exposer le retour arrière comme action dédiée, avec détection de l’extension et synchronisation des messages, tâches et fichiers BobWork après l’opération native. L’adaptateur P2 n’expose pas encore ce bouton. La présence de l’extension privée impose de conserver une détection de compatibilité.

## Validation

Le scénario réel avec IBM a accordé une écriture, refusé une seconde écriture, interrompu une commande et repris la conversation avec le même identifiant natif, depuis un nouveau HOME macOS isolé. Le modèle a conservé le nom de l’action refusée. Le fichier autorisé existait ; le fichier refusé était absent. Le retour arrière privé a ensuite restauré le fichier créé.

Les tests d’interface couvrent séparément les cartes, le composeur, les événements et les réponses aux questions dans le tour actif. Le parcours authentifié utilise le véritable adaptateur et le véritable Shell, sans lancer l’application macOS installée. Les sous-agents et les formulaires MCP génériques ne font pas partie de ce scénario réel.
