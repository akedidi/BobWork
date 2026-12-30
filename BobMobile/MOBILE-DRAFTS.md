# Brouillons mobiles

Le mode « Cet iPhone » enregistre automatiquement le texte, les mentions, les pièces jointes et le mode de travail des brouillons. La conversation sélectionnée est reprise au prochain lancement.

Ouvrir une nouvelle conversation conserve le brouillon précédent dans l’historique avec la mention « Brouillon ». Les demandes non envoyées peuvent être reprises, renommées, épinglées, archivées ou supprimées comme les autres conversations. Chaque pièce jointe reste associée à l’espace de fichiers de sa conversation.

L’indication sous la zone de saisie distingue l’enregistrement en cours de l’enregistrement terminé. En cas d’échec, un message et une action « Réessayer » apparaissent. Un brouillon n’est retiré qu’après l’enregistrement du message envoyé dans l’historique.

## Conservation

Deux fichiers alternés `composer-0.json` et `composer-1.json` sont stockés dans le dossier privé `bob-mobile-agent` de l’application. Ils contiennent les brouillons et les références de leurs fichiers ; les paramètres du compte IBM restent gérés séparément. Les écritures sont ordonnées et regroupées pendant la saisie (200 ms), puis déclenchées immédiatement au passage en arrière-plan.

Si une écriture est interrompue ou un fichier illisible, le dernier instantané complet disponible est repris. Si aucun instantané existant ne peut être lu, l’application affiche une erreur et bloque la saisie et l’envoi jusqu’à récupération, afin de préserver les données. Une fermeture forcée avant l’indication de sauvegarde peut perdre les toutes dernières modifications.

La conservation concerne le mode autonome mobile. Les conversations distantes continuent d’utiliser Bob Desktop.

## Validation

`npm run test:mobile-agent` inclut les tests des instantanés, des erreurs de lecture et d’écriture, de la séparation des brouillons, des pièces jointes et des limites de taille. Les scénarios iOS 16 et 17 vérifient la navigation, les mentions mixtes, le redémarrage, l’envoi, le passage en arrière-plan, le mode Plan et la suppression d’un brouillon.
