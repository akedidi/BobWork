# Bureaux distants sur iPhone et Duo

Touchez **Bob ▾** en haut du chat pour choisir **Cet iPhone** ou un bureau enregistré. La même liste est disponible dans la barre latérale sous **Bureaux distants**.

- **Ajouter un bureau** : donnez-lui un nom, puis scannez son QR code ou collez son lien privé depuis Bob Desktop → Réglages → Télécommande. L’app vérifie le serveur avant d’enregistrer la nouvelle connexion.
- **Basculer** : touchez le nom du bureau. Son historique, ses projets et ses outils sont rechargés depuis cet ordinateur. Un bureau hors ligne reste enregistré et peut être choisi à nouveau sans scan.
- **Renommer / Oublier** : utilisez **…** sur sa ligne. Oublier retire la connexion de cet appareil ; cela ne supprime aucun contenu de l’ordinateur.
- Le dernier bureau choisi est restauré au démarrage. **Déconnecter** conserve son entrée dans la liste.

Les tâches continuent sur leur ordinateur lorsque vous changez de bureau. L’app n’écoute que le bureau actif et ne fusionne pas les historiques. Le brouillon local de **Cet iPhone** reste en mémoire pendant la bascule.

La connexion unique des versions précédentes est migrée automatiquement. Les adresses et jetons sont stockés séparément dans le stockage sécurisé iOS ; les deux journaux de la liste ne contiennent que les noms, identifiants et dates.

Les notifications locales émises par le flux actif portent l’identifiant du bureau. Une ancienne notification push dépourvue de cet identifiant ne redirige pas automatiquement vers un chat lorsque plusieurs bureaux sont enregistrés.

## Validation iOS

Les tests natifs utilisent deux bureaux contrôlés par variante, avec les mêmes identifiants de conversation mais des titres différents, pour détecter les mélanges de contexte. Le scénario couvre aussi une réponse retardée de sept secondes, un bureau hors ligne, le renommage, le retrait et une relance complète.

Le serveur de modèle mobile contrôlé est `scripts/mobile-agent-ui-server.mjs` (port 8100). Les bureaux de `scripts/mock-server.mjs` utilisent 8099/8098 pour iPhone et 8097/8096 pour Duo, avec `BOB_MOCK_CONTROLS=1`. Le second bureau de chaque paire utilise le jeton de test `bob-mobile-office` et le titre `Conversation du bureau professionnel` via `BOB_MOCK_TOKEN` / `BOB_MOCK_TITLE`. `BOB_MOCK_PORT` choisit le port. Le premier garde les valeurs de test par défaut. Ces contrôles sont réservés aux serveurs de test et ne figurent pas dans l’application de production.

Utiliser exclusivement des simulateurs dédiés avec l’entrée `scripts/mobile-agent-ui-fixture.tsx` ; elle enregistre des identifiants fictifs. Ne pas l’installer sur un appareil contenant une vraie configuration.
