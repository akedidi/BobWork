# ICA sur Bob Mobile, sans desktop

Dans l’espace **Cet iPhone**, ouvrir **Compte et réglages**, choisir **IBM ICA**, saisir la clé ICA puis **Choisir un modèle ICA**. La liste provient du service configuré. **Tester l’accès au modèle** effectue un appel réel ; **Enregistrer** conserve ce profil dans le stockage sécurisé du téléphone.

Adresse ICA par défaut : `https://api.servicesessentials.ibm.com/v1`. L’adresse est modifiable dans les paramètres avancés ; le modèle peut aussi être saisi manuellement si le catalogue n’est pas accessible.

Le profil IBM Bob existant est conservé séparément. Changer de service recharge le profil associé et ne transfère pas la clé Bob vers ICA. Les conversations, fichiers et projets existants sont conservés. Une nouvelle installation propose ICA par défaut ; une configuration existante garde son service.

## Exécution

Le moteur utilise **LangGraph JavaScript** (`@langchain/langgraph/web`) dans l’application. Le graphe alterne les appels au modèle et les outils mobiles, avec une limite de 12 appels de modèle par exécution. L’adaptateur ICA utilise Bearer, `/models` et `/chat/completions`. Le protocole historique de la passerelle Bob reste disponible séparément.

Les outils de fichiers, la demande de permission, l’activité, les points de restauration, la compression du contexte et les sauvegardes de conversation restent gérés sur le téléphone. Une écriture autorisée en cours doit se terminer avant la fermeture de l’exécution, même si l’utilisateur interrompt la réponse. Une reprise ferme les appels d’outils restés sans résultat avant de poursuivre.

Ce mode ne nécessite ni Python, ni Agno hébergé, ni AgentOS, ni serveur Bob Work, ni connexion au desktop. Internet et une clé ICA valide restent nécessaires. Garder l’application ouverte pendant le travail ; cette intégration ne fournit pas un agent permanent lorsque iOS suspend l’application. Les outils réservés au desktop ne deviennent pas disponibles sur iPhone par l’ajout du framework. Les capacités de vision et d’appel d’outils dépendent aussi du modèle choisi.

Les contenus de conversation et les résultats d’outils nécessaires sont envoyés au service de modèles configuré. Les clés ne sont pas incluses dans l’historique ou le bundle de l’application. Aucun service LangSmith n’est configuré par Bob Mobile.

## Validation

`npm run test:mobile-agent` couvre les deux protocoles, la migration des profils, le graphe d’agent, les permissions et l’interruption. `npm run typecheck` vérifie les types.

`scripts/check-mobile-ica-live.mjs` effectue quatre scénarios opt-in : écriture autorisée, écriture refusée, interruption, puis reprise avec lecture. Il attend `BOB_API_KEY` dans son environnement et n’affiche pas la clé. `BOB_MODEL` permet de sélectionner un modèle différent. La clé ne doit jamais être ajoutée à ce fichier ni à une commande enregistrée dans le dépôt.

Le test iOS `BobMobileLiveUITests/testLiveICAStandalonePermissionsAndResume` valide les permissions, l’arrêt et une reprise après fermeture de l’application contre ICA. Il est activé uniquement par `BOB_MOBILE_LIVE_ICA=1` sur un simulateur de validation dédié, avec un profil préparé dans son stockage sécurisé.
