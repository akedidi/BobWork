# Bob Shell 2.2 — protections d’exécution dans BobWork

## Choix du moteur

Dans **Réglages → Accès & permissions → Exécution**, activez Sandbox puis choisissez le moteur Bob Shell.

- **macOS — processus complet** reste le choix par défaut des installations existantes. Il conserve le HOME temporaire, le confinement du processus Bob et de ses enfants, les quotas et les intégrations hôtes existantes.
- **Bob Shell 2.2 — commandes natives** lance `bob run --sandbox`. Le processus Bob conserve son environnement utilisateur et son historique ; ses commandes sont isolées par Bob. Ce mode ne confine pas le processus Bob lui-même. Le dossier temporaire et les caches de session sont séparés ; les limites CPU, mémoire, taille de fichier et durée restent appliquées.

Les deux enveloppes ne sont pas empilées. Avec les règles macOS actuelles, le runtime natif ne peut pas créer son socket interne (`listen EPERM` observé avec le runtime officiel 2.2.0). Le mode macOS fixe donc `BOB_SANDBOX=false` dans son processus enfant pour éviter une activation native implicite dans un profil incompatible ; le confinement macOS reste actif. Le mode natif utilise `--sandbox`, sans `--allow-sandbox-bypass`.

Si MCP, Chrome visible ou une version incompatible est nécessaire, BobWork conserve le mode macOS. Si ce retour faisait perdre une règle native explicite de fichiers/réseau ou la désactivation du Web, la tâche est refusée avant lancement. Les permissions ne sont pas élargies silencieusement. L’activité indique le choix effectivement demandé par BobWork et sa raison.

## Contrôle des commandes

`--command-security` est ajouté aux appels `bob run` lorsque le Shell installé l’annonce : tâches planifiées, petits appels auxiliaires et conversations sur les anciens Shell. Les conversations compatibles utilisent désormais ACP ; celui-ci lit `isCommandSecurityEnabled=true` dans la politique de session et conserve son flux interactif de sécurité et d’approbation. ACP 2.2 ne propose pas le drapeau `--command-security`. Voir [le transport ACP](bob-shell-acp.md) pour les différences de contrat. Selon le contrat IBM, le contrôle porte aussi sur les commandes des sous-agents et refuse une commande lorsque sa vérification de sécurité ne peut pas aboutir.

Ask interdit explicitement les groupes Execute, Edit, Todo et Mode. Plan interdit Execute et garde les restrictions natives de modification des documents. Les hooks exécutables et agents de packs restent désactivés dans Ask/Plan. Aucun groupe interdit ne peut être réactivé par une case d’auto-approbation.

## Règles du projet pour le moteur natif

BobWork lit les règles natives dans `<projet>/.bob/settings.json` puis prépare une politique limitée à la session. Les octets d’origine sont restaurés après la tâche ; une modification concurrente externe n’est pas écrasée.

Exemple :

```json
{
  "sandbox": {
    "command": {
      "allowedDomains": ["registry.npmjs.org", "github.com", "*.githubusercontent.com"],
      "deniedDomains": ["private.example.org"],
      "denyRead": ["confidential"],
      "denyWrite": ["protected.txt"]
    }
  }
}
```

- Les chemins relatifs sont rattachés au dossier du projet.
- Le dossier du projet reste accessible. `allowed_files` du projet, les pièces jointes et `sandbox.command.allowRead` ajoutent des références en lecture seule. Une autorisation de lecture n’ajoute aucun droit d’écriture.
- Les écritures supplémentaires de `sandbox.command.allowWrite` doivent rester dans le projet. Les interdictions explicites sont conservées. Les dossiers racines trop larges et les liens physiques multiples dans le projet sont refusés comme avec le mode macOS.
- Une liste `allowedDomains` explicite vide interdit le réseau des commandes. Sans liste explicite et avec le Web actif, les domaines publics sont disponibles ; les refus natifs pour les adresses privées restent appliqués. La désactivation du Web impose une liste vide, même si le projet autorise des domaines.
- Le réseau des commandes passe par les mécanismes proxy natifs. Des outils qui utilisent des connexions directes non HTTP, des services locaux ou certains mécanismes macOS peuvent nécessiter un autre mode explicitement choisi.
- Les requêtes d’inférence IBM du processus Bob sont distinctes du réseau des commandes.

Une seule exécution BobWork peut modifier les permissions d’un même workspace à un instant donné. Une seconde tâche Bob de ce workspace est refusée avec un message explicite ; elle peut être relancée après la première. Les sous-agents d’une même exécution et les projets distincts ne sont pas bloqués par ce verrou.

Pour les nouvelles conversations ACP avec l’isolation macOS, BobWork conserve désormais une copie privée de l’historique natif par conversation et la restaure dans le prochain HOME temporaire. Les réglages et le coffre ne sont pas copiés ; les clés globales et requêtes de permission périmées de cette copie sont nettoyées.

Lors d’un changement d’isolation ou pour un ancien historique absent, BobWork vérifie en lecture seule que l’identifiant de reprise existe dans l’historique du HOME retenu. Si l’ancien historique appartenait à un HOME temporaire supprimé, ou si le format du stockage est inconnu, une nouvelle session Shell reçoit le résumé et les huit derniers messages conservés par BobWork (jusqu’à 2 000 caractères par message). L’historique et la configuration conservés ne sont pas modifiés ; cette reprise de contexte ne reconstitue pas l’état interne d’une ancienne tâche Shell.

## Activité et limites de validation

L’activité affiche les protections sélectionnées, les commandes bloquées et les motifs fournis par le Shell. Les informations sont conservées dans les événements de tâche et les traces de conversation ; les secrets sont expurgés. Un refus d’outil n’est pas, à lui seul, transformé en erreur fatale si Bob poursuit avec une action autorisée. Le résultat terminal du Shell reste déterminant.

Le contrôle du modèle de sécurité IBM n’a pas été exercé avec un compte authentifié dans cette livraison. L’intégration des paramètres est testée ; le contrat IBM de contrôle des sous-agents est vérifié dans la documentation et l’adaptateur natif. Les essais locaux du runtime officiel couvrent le confinement réel des commandes et de leurs processus enfants, les fichiers témoins, les références en lecture seule, les règles de projet, les domaines publics autorisés/interdits et le refus d’un service local.

Le parcours ACP authentifié d’accord, de refus, d’interruption et de reprise a ensuite été validé dans P2 avec le Shell officiel et l’isolation macOS. Cette validation ne remplace pas un essai spécifique de rejet de commandes dangereuses par le modèle de sécurité.
