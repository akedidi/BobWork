# Contrôle visuel Bob Mobile — 29 décembre 2026

Le contrôle visuel est accepté pour la direction ChatGPT iOS adaptée à Bob. Il ne vaut pas validation fonctionnelle complète de BobWork ni identité au pixel près.

## Références et preuves

- Source : https://apps.apple.com/fr/app/chatgpt/id6448311069, consultée pendant cet audit.
- Capture source : [capture officielle](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/00-chatgpt-ios-official-reference.png>), 3450 × 1938 pixels, page Safari contenant les captures marketing officielles.
- Zone source : [recadrage de la conversation](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/comparisons/reference-app-content.png>), rectangle `(2929, 300, 3284, 1080)`, 355 × 780 pixels. La taille logique et la densité de la capture marketing originale sont inconnues.
- Implémentation native : [clair](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/62-mobile-conversation-light.png>) et [sombre](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/65-mobile-conversation-dark.png>), 1206 × 2622 pixels, soit 402 × 874 points à une densité de 3.
- Format Duo : [panneau corrigé](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/duo/61-mobile-bob-options.png>), 1398 × 2034 pixels, soit 466 × 678 points à une densité de 3 ; la zone système latérale est réservée.
- Comparaison commune : [vue générale](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/comparisons/mobile-overview.png>) et [en-tête / saisie](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/comparisons/mobile-controls.png>). Ces deux planches ont été ouvertes et inspectées.

![Comparaison générale](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/comparisons/mobile-overview.png>)

![Contrôles comparés](</Users/anis/Documents/ChatGPT/Bob work 2/ux-general-20261229/screenshots/comparisons/mobile-controls.png>)

## Normalisation et état

Les images sont redimensionnées en conservant leurs proportions ; aucun écran n’est reconstruit. Les captures natives sont réduites depuis leur densité de 3. La référence marketing est un recadrage destiné à comparer la structure et les contrôles ; sa densité originale n’est pas déductible de la page Safari.

La référence montre une réponse longue sur un marathon ; Bob montre une réponse courte de recette. Le « avant » montre un accueil sombre avec un brouillon. Ces états et contenus différents empêchent une mesure de fidélité au pixel ou une comparaison de la hauteur des réponses. La cible retenue est la composition de la conversation, le contraste, les contrôles arrondis et la barre de saisie.

L’application est native React Native, pas une maquette web. Les preuves viennent de XCTest sur les simulateurs dédiés. Le clavier a été détecté et les positions du champ et du bouton comparées à ses limites dans les tests ; les captures de fenêtre d’application n’incluent pas toujours le clavier système.

## Surfaces contrôlées

| Surface | Constat final |
| --- | --- |
| Police et typographie | Police système iOS ; messages en 16/24 points, titre Bob compact, texte secondaire moins dominant. Aucun remplacement par une police décorative. |
| Espacement et disposition | En-tête de 56 points ; saisie sur une ligne, extensible ; contrôles principaux de 44 points ; réponse avant le détail d’activité ; fermeture accessible sur Duo. |
| Couleurs | Fonds neutres clair/sombre, texte lisible, bulle utilisateur bleu pâle en clair. Couleurs sémantiques conservées pour permissions et erreurs. Contraste numérique exhaustif non mesuré. |
| Images et icônes | Avatar Bob existant et bibliothèque d’icônes utilisés. Aucun logo OpenAI recopié ou redessiné. Les icônes sont nettes dans les captures natives. |
| Texte produit | Libellés Bob, choix Agent / Question / Plan, état IBM et limites du moteur mobile explicites. Les mentions Shell inutiles à l’état autonome sont masquées. |

## Historique des corrections

1. **P1 — Saisie trop dense et hiérarchie éloignée de la référence.** Ancienne saisie sur deux lignes avec le mode dans la barre. Correction : mode dans l’en-tête et rangée compacte avec ajout, texte, dictée et envoi. Preuves : planches générale et contrôles.
2. **P2 — Activité intercalée avant la réponse.** Correction : activité regroupée après le dernier élément visible de chaque échange, y compris après interruption. Preuve : capture 62 et test de regroupement.
3. **P1 — Fermeture masquée sur Duo.** Le panneau utilisait toute la largeur physique et son bouton tombait sous la zone système. Correction : respect des marges système du téléphone. Preuve initiale : `ios-duo-first-attachments/55E6DA32-ED4E-49F4-9584-43C76F1496FB.png` ; preuve après correction : `screenshots/duo/61-mobile-bob-options.png`. Le scénario 19 et la revue/restauration 20 passent sur Duo.
4. **P2 — Actions et indicateurs répétés.** Correction : actions du message depuis sa bulle, indicateur de sauvegarde visible pour un vrai brouillon ou une erreur, accès aux fonctions Bob dans les menus. Preuves : captures 62, 63 et 65.

## Différences Bob acceptées

- Nom et avatar Bob, sélecteur d’espace Mobile / Desktop et modes Agent / Question / Plan.
- Activité, permissions, projets, skills, intégrations, revue et restauration propres à Bob.
- Envoi / arrêt effectifs et dictée existante ; aucune fausse conversation vocale ajoutée pour imiter le bouton vocal de la référence.
- Panneaux limités à 560 points et marges système sur Duo ; pas de copie de l’habillage marketing de l’App Store.

## Contrôles et limites

Scénarios natifs 19 et 20 validés sur iPhone et Duo : options, mode, message, menu, brouillon après relance, thèmes, revue avec ligne de fichier, aperçu de restauration et restauration après relance. La logique, TypeScript et les exports de production passent.

Aucun problème visuel P0/P1/P2 encore observé dans les captures acceptées. Les limites fonctionnelles détaillées du rapport général restent ouvertes : anciens scénarios Desktop, un scénario de modification de projet mobile, appareils physiques, Android natif, VoiceOver et services IBM réels.

P3 : comparaison future avec des écrans ChatGPT fournis dans exactement le même état, et vérification humaine de la taille de texte agrandie et de VoiceOver.

## Checklist d’implémentation

- [x] Composition, typographie, couleurs, images et texte comparés.
- [x] Contrôles d’en-tête et de saisie inspectés dans une comparaison commune.
- [x] Défaut de panneau Duo corrigé puis recapturé.
- [x] Fonctions Bob accessibles et différences intentionnelles documentées.
- [x] Limites de la comparaison et de la recette fonctionnelle explicites.

final result: passed
