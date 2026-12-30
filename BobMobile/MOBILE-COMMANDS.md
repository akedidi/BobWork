# Commandes « / » dans Bob Mobile

Saisir `/` dans le prompt affiche les suggestions. La sélection insère la commande ; le bouton Envoyer l’exécute. Les noms restent ceux de Bob Desktop, avec des descriptions en français, anglais ou espagnol.

Dans une session distante, le catalogue est fourni par le bureau sélectionné (`/api/v1/slash-commands`). Le mode autonome propose les 18 noms du catalogue de repli Desktop, avec les adaptations suivantes :

| Commande | Action sur le téléphone |
| --- | --- |
| `/help` | Afficher toutes les commandes et leurs descriptions. |
| `/init [consignes]` | Analyser les fichiers de la conversation et proposer AGENTS.md. Mode Agent et autorisation d’écriture habituelle requis. |
| `/clear` | Commencer une nouvelle conversation ; conserver l’ancienne dans l’historique. |
| `/copy` | Copier la dernière réponse de Bob. |
| `/condense`, `/compact` | Résumer le contexte envoyé au modèle ; conserver les messages visibles et les fichiers. |
| `/exit`, `/quit`, `/close` | Ouvrir le choix des espaces de travail. |
| `/resume` | Ouvrir l’historique. |
| `/team` | Ouvrir le réglage de l’équipe IBM. |
| `/manage-secrets` | Ouvrir la gestion des accès des extensions. |
| `/mcp` | Ouvrir la bibliothèque des extensions et connecteurs. |
| `/mode [agent\|ask\|plan]` | Choisir un mode, ou ouvrir le sélecteur sans argument. |
| `/skills` | Ouvrir le catalogue filtré sur les skills, pour insérer une mention. |
| `/status` | Afficher l’état, le mode, la consommation et la présence d’un contexte condensé. |
| `/docs` | Ouvrir la documentation officielle Bob dans l’application. |
| `/logs` | Afficher le diagnostic mobile ; les journaux Shell sont sur le bureau distant. |
| `/bug` | Préparer un diagnostic partageable via la feuille de partage du système. |
| `/settings` | Ouvrir les réglages, dont le thème clair/sombre. |
| `/permissions` | Expliquer les autorisations des fichiers et connecteurs du mode mobile. |

Les commandes sans argument refusent les arguments supplémentaires. Une commande inconnue reste dans le brouillon avec une indication ; elle n’est pas envoyée au modèle. Les chemins de fichiers, les URL et les commandes placées au milieu d’un texte restent du texte. Les pièces jointes d’un brouillon sont conservées lors des actions de navigation.

`/condense` appelle le modèle IBM configuré, comme la condensation automatique. Un échec ou une interruption conserve le contexte précédent. La commande `/init` est affichée telle qu’elle a été saisie ; les instructions adaptées au travail sur les fichiers mobiles sont transmises au modèle. Les actions d’aide, de navigation et de réglages ne font pas de requête au modèle.

Le diagnostic partageable contient uniquement le type de plateforme, le mode, l’état, des compteurs, la consommation et un éventuel code d’erreur. Il ne contient ni clé, ni contenu des messages, ni contenu de fichiers. Aucun envoi de diagnostic n’a lieu automatiquement.
