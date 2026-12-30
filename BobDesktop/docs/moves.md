# Bot

Bot est la conversation persistante avec l’agent proactif de Bob Work. L’entrée
**Bot** de la barre latérale ouvre directement son chat durable, sur toute la
largeur disponible. Les sujets, suivis et préférences se pilotent en conversation :
confier un suivi, préciser ses sources, corriger une note, mettre en pause ou arrêter.
Le chat réutilise le fil normal (messages, pièces jointes, dictée, activité repliée,
permissions). Pas de tableau d’initiatives ni de formulaires d’objectifs lourds —
les consignes et résultats restent dans le fil ; les contrôles se retrouvent aussi
dans Réglages → Proactivité de Bot.

Modèle utilisateur : *Proactivité ON → Dot propose depuis l’historique et tes
connexions (MCP / OAuth / projets). Pause ou dismiss une suggestion ; interrupteur
maître dans Réglages pour le silence — pas de labyrinthe « activer chaque veille ».*

## Différence avec une demande ordinaire

Une demande ponctuelle (« analyse ce fichier maintenant ») reste une exécution
sur demande, même si elle est déléguée en arrière-plan. Le Bot devient proactif
lorsqu’une responsabilité et ses sources sont enregistrées : il peut être
sollicité par le superviseur sans nouveau message utilisateur.

Le mécanisme livré est local et explicite :

1. SQLite conserve responsabilité, préférences, sources suivies et état des travaux.
2. Un service dans Bob Work vérifie le contexte environ toutes les 60 secondes,
   ainsi que lors d’événements de l’application et du réveil du Mac. Les fichiers
   suivis sont relus dans leur périmètre autorisé pour comparer leurs empreintes.
3. Un changement pertinent ou un réexamen arrivé à échéance peut déclencher le
   modèle. Le modèle reçoit objectif, données actuelles et travaux connus ; il
   choisit de rester silencieux, de proposer une action, ou de préparer un travail
   en lecture seule si l’autonomie enregistrée le permet.
4. Les contrôles vérifient sources, déduplication, pause, heures calmes et budgets.
   Le travail effectif utilise le pipeline et les permissions habituels, puis son
   résultat ou sa demande d’accord revient dans le chat persistant.

Le superviseur construit donc des prompts automatiquement ; le raisonnement
reste celui du même modèle. La différence porte sur l’origine du déclenchement,
l’état durable et le suivi du travail. Une conversation seule, sans veille active
ni responsabilité, conserve le comportement d’un chat ordinaire. Ce service
fonctionne quand Bob Work et le Mac sont actifs ; il ne surveille pas tous les
comptes externes et ne constitue pas un service cloud permanent.
Voir aussi `bot-always-on-cloud.md` (limites honnêtes) et la télémétrie locale
`moves_telemetry` (silence vs conseils) pour caler les budgets 1–2 pistes/jour.

Les preuves par défaut incluent l’historique de conversation, les projets actifs,
les accords en attente et les MCP configurés — pas seulement une veille fichier.
Les suggestions proactives restent dans le chat Bot **sur macOS** (barre latérale →
Bot) — pas de résumé télémétrie ni compteurs de scans sur Accueil / Inbox, et
**pas de relais vers Telegram**. Telegram est uniquement un client distant pour
le chat et le contrôle Bob ; Dot / Bot ne s’y ouvre pas et n’y pousse pas de
tips, digests ni menus « Suggestions Bot ».

### Veille offres emploi (client final)

Responsabilité durable, souvent **soft-activée** si l’historique parle déjà
d’offres architecte / tech lead (sans case à cocher obligatoire), sinon via
chat (`set_goal` / `configure.jobWatchEnabled`) ou Réglages → Bot. Une pause
ou un retrait est respecté (pas de réactivation forcée). Critères typiques :
architecte solution / cloud / IA ou tech lead, Île-de-France, **client final
uniquement** (exclusion dure ESN / SSII / staffing / prestation), 100 % remote
comme plus.
De temps en temps (budgets tips / heures calmes / proactivité maître), Bot
**lance la recherche tout seul** (pas de « confirme pour lancer ») et présente
1–2 pistes avec titre, employeur, pourquoi ça colle, note remote, lien si dispo —
ou dit clairement qu’il n’a rien de fiable — puis « Tu veux que je prépare le CV /
compare le package ? ». La confirmation reste réservée aux actions irréversibles
(candidature, e-mail, dépense…). La découverte reste sans outils ; la recherche
live passe par une délégation Ask (web / MCP) quand disponibles. Sans réseau /
modèle, la veille et le format de suggestion restent en place.

## Comportements

L’utilisateur peut confier une responsabilité, nommer l’agent, donner ses préférences,
lui demander ce qu’il retient, corriger ou oublier une note, suivre un fichier dans
un projet connecté, fixer une priorité ou une condition d’arrêt, et mettre la veille
en pause. Le modèle doit enregistrer les changements avec `manage_moves` avant de
les confirmer. Une pause suspend les nouvelles initiatives ; l’annulation d’un
travail déjà délégué est une opération distincte.

Le superviseur observe les changements du contexte autorisé, les tâches, les résultats
et les fichiers explicitement suivis. Il se réveille aussi au retour de macOS.
Il regroupe les événements et vérifie le contexte chaque minute ; il ne sollicite
pas systématiquement le modèle. Un changement peut déclencher une analyse après
30 secondes. Sans changement, le modèle choisit un réexamen entre 30 et 180 minutes
(plafonné à 60 minutes si l’analyse reste silencieuse, pour garder le Bot vivant).
Si une suggestion reste sans réponse plus de deux heures, le Bot la relance une fois
par jour ; sinon, après plusieurs heures de silence avec des responsabilités actives,
il envoie un court check-in quotidien pour rester visible. Heures calmes, fuseau et
limites persistantes s’appliquent. Les sources d’un
projet dont la responsabilité est en pause sont exclues de la découverte tant
qu’aucune autre responsabilité active ne les couvre. Une initiative sans
attribution n’est rattachée automatiquement que si une responsabilité active
correspond de manière unique ; ses résultats reviennent ainsi au bon agent.

L’analyse proactive n’a aucun outil. Elle peut rester silencieuse, proposer un
travail, préparer une recherche ou un brouillon en lecture seule, ou demander une
décision. Le contexte et les preuves sont bornés ; les identifiants inventés sont
rejetés. Une même preuve ne déclenche pas de nouveau travail simplement parce que
le modèle reformule sa proposition. Une source réellement modifiée permet une
nouvelle analyse. Les suites automatiques sont limitées en profondeur et en
parallélisme (deux préparations). Une question sans nouvelle donnée doit attendre
la réponse de l’utilisateur.

Le tour de chat du propriétaire utilise toujours le mode Ask, sans équipe générique
ni plan d’implémentation, même si le mode global est Orchestrator ou Plan. Les travaux
indépendants passent par `manage_moves launch` et gardent leur propre mode. Une demande
explicite de mémorisation reconnue est contrôlée avant livraison : la confirmation
requiert une opération mémoire réussie pendant ce tour, avec une reprise ciblée si
elle manque. Une question de clarification ou un blocage explicite reste possible.

Le tour de chat du propriétaire est une supervision conversationnelle en lecture
seule dans le harnais Agno : une délégation effectivement enregistrée peut être
confirmée sans attendre sa réalisation. Chaque travail délégué garde son propre
cycle, son mode et ses contrôles de livraison. Une consultation de travail ne
constitue jamais un retour « déjà terminé » ; seul un feedback explicite modifie
sa pertinence. Le chat ne demande pas de plan d’implémentation pour une simple
confirmation de délégation.

La réponse enregistrée du propriétaire reprend son dernier message final, sans
y ajouter ses commentaires entre appels d’outils. Les appels d’outils restent
consultables dans l’activité.

Le chat reste disponible pendant le travail de fond. Les travaux explicitement
délégués (quatre simultanés au maximum) passent par le pipeline Bob/Agno normal.
Ils utilisent Ask pour les recherches ; une demande explicite de création ou de
modification choisit Agent, avec ses permissions. Ils reçoivent les préférences enregistrées du propriétaire : notes globales et
notes limitées au projet concerné. Une règle de TVA pour une offre ne doit pas
écraser les montants TTC explicitement fournis dans un autre projet.
Les résultats, blocages et demandes d’accord sont publiés une seule fois comme
messages ordinaires dans le fil du propriétaire. Les réponses consécutives des
chats propriétaires Bot sont conservées : un second résultat ne doit jamais
masquer le premier comme s’il s’agissait d’une reprise de la même réponse. L’agent principal coordonne aussi
des agents spécialisés durables, chacun avec son chat, ses notes et ses objectifs.
Ils partagent le Mac et les comptes ; ce ne sont pas des espaces multiutilisateurs.

## Mémoire et suivis en conversation

Un suivi demandé en pause est enregistré directement avec `enabled=false` ; sa création n’active ni l’agent ni la proactivité. Corriger le texte d’un suivi conserve son titre, son projet et sa pause lorsque ces champs ne sont pas modifiés explicitement. Modifier un suivi existant ne reprend pas un propriétaire mis globalement en pause.

Les notes peuvent être limitées à un `scopeLabel` (dossier nommé), même sans projet connecté. Le texte explicite « Pour le dossier … » détermine ce rattachement et prend priorité sur un nom de dossier erroné fourni par le modèle. Les travailleurs reçoivent les préférences globales et celles de leur périmètre seulement. `remember` accepte `instruction` et son alias `content` ; une correction désigne un identifiant réellement existant. Un oubli inconnu n’est pas confirmé comme réussi.

Lorsqu’une demande explicite de mémoire a été confirmée sans opération réelle, la reprise présente un seul contrôle natif, avec le bon verbe imposé. Elle ne peut produire l’accusé de réception natif qu’après confirmation effective du stockage. La langue de la demande prime pour cet accusé. Une sortie constituée uniquement d’une enveloppe technique n’est pas une réponse visible ; une note effectivement enregistrée reçoit alors une confirmation courte.

Les demandes ponctuelles sans projet ne sont pas rattachées automatiquement à l’unique responsabilité globale. Le modèle doit fournir `goalId` pour un rattachement explicite ; un identifiant inconnu ou hors périmètre est rejeté. Un projet connecté peut conserver son unique responsabilité locale.

Les versions des preuves de tâche sont enregistrées dans la proposition : présenter le même fait sous forme de tâche ou de blocage ne permet pas de ressusciter un refus. Une modification effective des faits peut autoriser une nouvelle proposition.

## Décisions, blocages et idées issues de l’historique

Un registre persistant suit les accords en attente et les travaux bloqués. Pour
les délégations du Bot, le premier rappel d’accord arrive après 15 minutes par
défaut. Pour un autre travail couvert par une responsabilité active, un premier
signal peut arriver après deux minutes. Les rappels suivants sont espacés : au
moins quatre heures pour un accord, une heure pour un blocage, puis 24 heures
avant le troisième rappel. Chaque point reçoit au maximum trois avis ; un agent
publie au maximum quatre récapitulatifs par jour, espacés d’au moins 15 minutes,
avec trois points au maximum par récapitulatif. Les heures calmes s’appliquent.

Ces rappels sont déterministes : ils ne donnent aucun accord et ne relancent
aucune opération. « Reviens dans deux heures » reporte le rappel ; « ne me
relance plus sur ce point » le coupe sans modifier le travail. Un accord ou un
refus doit désigner explicitement l’action. Un simple « oui » à un récapitulatif
ne valide aucune permission. Quand l’accord ou le blocage disparaît, le registre
résout le point. Pause, archivage et refus empêchent les nouvelles investigations.
Un diagnostic automatique bloqué n’engendre pas une chaîne de diagnostics.

Un blocage peut déclencher un diagnostic en lecture seule ou une étape
indépendante utile, en citant les informations manquantes. Deux préparations
peuvent calculer en parallèle ; les travaux en attente d’accord ne consomment
pas ces deux places, tout en restant comptés dans le plafond de quatre travaux
ouverts. Le Bot ne contourne jamais l’opération bloquée.

Avec l’autorisation de consulter les conversations, le Bot recherche aussi des
pistes dans l’historique : idées remises à plus tard, envies ou améliorations déjà
évoquées. Il reçoit un extrait réel, sa date, son auteur et le contexte récent de
la conversation afin d’écarter les idées livrées ou abandonnées. Une suggestion
`idea` exige une citation exacte vérifiée et un lien vers la conversation
d’origine. Elle n’est jamais implémentée automatiquement et reste limitée à une
suggestion par projet et par jour. Les propres suggestions précédentes du Bot
ne deviennent pas de nouvelles idées par récursion.

Cette recherche utilise des indices lexicaux et des pages bornées, renouvelées
toutes les six heures ; elle ne relit pas exhaustivement tout l’historique à
chaque minute et n’est pas une recherche sémantique complète. La présence de la
citation est contrôlée par le code ; sa pertinence et l’interprétation de l’état
réel de l’idée restent dépendantes du modèle.

## Contrôles et données

SQLite conserve conversations, notes, responsabilités, sources suivies, évaluations,
travaux et livraisons. La reprise ne rejoue pas une action dont le lancement est
ambigu. Une réservation atomique empêche le double lancement et une clé de livraison
évite de publier deux fois le même résultat.

Seuls les chats Bot enregistrés peuvent utiliser les contrôles. Les travailleurs
et les documents observés ne peuvent pas modifier l’agent. Les fichiers suivis
restent dans les projets connectés, y compris après résolution des liens symboliques.
La révocation retire aussi les résumés dérivés du contexte du modèle. La mémoire
de l’agent est distincte du coffre ; les secrets ne doivent pas être mémorisés.

La première ouverture crée le chat, sans activer l’observation. Une responsabilité
confiée dans la conversation l’active. La proactivité dispose par défaut des sources d’historique, de projets et
d’intégrations déjà autorisées ; ces sources restent désactivables séparément. La
mémoire générale garde son option distincte et reste exclue par défaut.
La découverte utilise le fournisseur configuré : Bob, ICA, API compatible OpenAI
(dont oMLX local) ou API Anthropic. Les données autorisées sont transmises à ce
fournisseur. Aucun nouveau compte externe n’est connecté automatiquement.

Les préparations automatiques utilisent Ask, lecture seule. Les travaux de recherche délégués sont aussi en lecture seule par défaut ;
les travaux d’action explicitement demandés utilisent les permissions Bob normales. Les actions externes ne sont
pas autorisées par le contenu d’une source. Les accords peuvent être demandés dans
le chat ; ils empruntent la procédure d’approbation existante. Un accord explicite
peut être accompagné de restrictions sur les autres fichiers ou sur l’exécution.
Un refus ou un accord ambigu conserve le blocage et impose une nouvelle réponse
de l’utilisateur ; le modèle ne doit pas contourner ce blocage par une relance.
Dans Agno, la transmission d’un accord termine immédiatement le tour du
propriétaire par un accusé de réception ; elle ne termine pas le travail délégué.
Les accords répétés sont idempotents et ne relancent rien. Une correction de
livraison reprend le plan courant et doit actualiser ses étapes sur preuve,
sans les déclarer automatiquement terminées. Les validations des
fichiers produits restent actives. Une analyse sans livrable peut signaler un
blocage ou des informations manquantes sans prétendre à une validation de fichier.

## Dots et Grok Bots : correspondance et limites

| Comportement documenté | Dans Bot |
| --- | --- |
| Conversation comme interface principale | Livré, chat Bob normal |
| Rôle, préférences, mémoire corrigible et oubli | Notes et contrôles persistants par agent |
| Continuer à parler pendant le travail | Travaux asynchrones et résultats dans le même fil |
| Initiatives entre conversations et réveil choisi | Superviseur local, événements, silence et réexamen adaptatif |
| Suivi des changements et des résultats | Preuves, déduplication, suites bornées, questions et décisions |
| Plusieurs travaux et agents spécialisés | Délégation locale et chats durables coordonnés |
| Outils, sources et approbations | Pipeline Bob/Agno, plugins/MCP déjà connectés et permissions existantes |
| Travail quand le Mac est éteint, ordinateur cloud | Non livré : nécessite un service distant |
| Même agent dans Slack/iMessage/WhatsApp | Non livré : aucun nouveau transport de messagerie |
| Appels audio temps réel, téléphone | Non livré ; dictée du chat Bob conservée |
| Team Bots, identité et ACL d’entreprise | Non livré ; agents locaux sous les mêmes comptes |
| Coffre de paiement et formulaire sécurisé dans un ordinateur cloud | Non livré ; coffre et authentification Bob existants conservés |
| Nouveaux déclencheurs de comptes externes | Non livré ; les connecteurs existants restent utilisables sous leurs permissions |

Bot fonctionne tant que Bob Work tourne sur ce Mac. Ce périmètre ne constitue
pas une parité complète avec les services hébergés Dots et Grok Bots. Les routines
planifiées et règles Watchers existantes gardent leurs mécanismes propres ; Bot
ne les transforme pas en ordinateur cloud.

Références consultées :

- [Dots](https://learn.chatgpt.com/docs/dots), [contrôles](https://learn.chatgpt.com/docs/dots/controls), [tâches et mémoire](https://learn.chatgpt.com/docs/dots/tasks-and-memory).
- [Grok Bots](https://docs.grok.com/grok-bot/bots), [fonctionnement](https://docs.grok.com/grok-bot/how-grok-bot-works), [chat](https://docs.grok.com/grok-bot/chat-and-collaboration).
- [LobeHub Agent Signal](https://github.com/lobehub/lobehub/blob/canary/packages/openapi/src/services/agent-signal.service.ts) pour le réveil contextuel.
- [Agno](https://docs.agno.com/) pour les agents, équipes et contrôles humains déjà utilisés dans Bob.

L’implémentation réutilise React, Tauri, Tokio, SQLite et Agno. Elle ajoute un
superviseur et des contrôles de conversation, sans second framework d’orchestration.
Les schémas `resources/ica-agno/moves-tool.json` et `calculator-tool.json` sont
partagés par Rust et Python. L’outil de calcul évalue uniquement une expression
arithmétique bornée, sans shell ni accès fichier, pour vérifier les totaux et
pourcentages au lieu de les laisser au calcul mental du modèle.

## Vérifications

Tests ciblés : 51 Rust Bot, 55 harnais Agno, 3 protocole Agno, 3 calculateur, 7 sauvegardes de base,
39 Python et les suites frontend ciblées réussis (90 chat/i18n, 57 composeur,
puis 9 tests libellés/catalogues après ajout du calculateur et 15 tests
messages/vue Bot après correction des résultats adjacents, dont deux nouvelles
régressions) ;
TypeScript et build Vite réussis. Les cas couvrent mémoire/correction/oubli,
isolation des chats, sources réelles et échappement de projet, pause/reprise,
expiration, preuves modifiées, concurrence, reprise, déduplication, permissions et
publication idempotente. Le contrat de lecture seule accepte une question ou un
blocage sans désactiver la validation des fichiers déclarés.

Les essais natifs utilisent `Bob Work-test.app`, identifiant
`com.bobwork.desktop.test`, avec données séparées et oMLX/Qwen local. Les clés IBM
et ICA disponibles refusent l’authentification (401) et Bob Shell est absent ; leur
parcours réel ne peut donc pas être validé ici. Le rapport `live-test/rapport.md`
détaille les premiers essais réellement exécutés, distincts des tests unitaires.
Le rapport `moves-20261214-dots-usage/rapport.md` dans le dossier de livraison
complète cette validation avec les scénarios métier Dots : séminaire, offre,
priorités concurrentes, approbations et correctif logiciel. Les données sont
synthétiques et locales ; les services Dots/Grok ne sont pas exécutés en parallèle.
Le dernier parcours logiciel natif a corrigé un fichier, demandé deux accords
séparés, exécuté trois tests réellement réussis, puis livré une seule fois son
résultat ; la vérification indépendante a confirmé le code et les tests inchangés.
Son explication initiale était néanmoins fausse et a dû être corrigée par une
revue après feedback avec la version initiale fournie. Une modification de deux
fichiers Séminaire, sans message au chat, a aussi déclenché une unique initiative
avec budget de 3 575 TTC vérifié par calculateur et décision humaine demandée.
La campagne `bot-proactive-20261214/rapport.md` ajoute un rappel natif d’accord,
son report de deux heures sans consentement, une idée CSV retrouvée avec citation
exacte et lien d’origine, et un diagnostic automatique du devis GBP bloqué. La
piste PDF déjà livrée n’a pas été reproposée. L’ancienneté de l’accord a été
simulée pour tester le délai du rappel ; modèle, outils et livraison ont réellement
fonctionné dans l’application. Un premier passage s’est arrêté avant l’appel
écriture ; une reprise explicite a atteint la vraie permission native. Une pause
mal adressée par le modèle a révélé un défaut de cible : les identifiants de
pause sont désormais résolus ou rejetés, jamais ignorés silencieusement.

La préférence de résumé en cinq lignes n’est pas toujours respectée par le modèle.
La compilation debug fournie utilise le runtime Agno du worktree local ; ce
bundle de validation ne constitue pas une distribution autonome portable.

Les suites complètes antérieures ne sont pas entièrement vertes : frontend
603 réussites / 1 échec PluginsView reproduit sur le snapshot initial ; Rust
714 réussites / 13 échecs hors Bot / 6 ignorés. Tous les échecs Rust n’ont pas
été confirmés sur le snapshot initial. Aucun compte externe n’a été sollicité
pour envoyer ou publier un message pendant ces tests.
