# Watchers macOS

La section **Watchers** du menu de gauche permet de créer, modifier, activer,
mettre en pause, dupliquer et supprimer une règle, puis de consulter son historique.
La duplication crée une copie en pause. Le skill intégré `watchers` donne accès
aux mêmes opérations depuis une conversation Agent/Orchestrator (permission Edit ;
Bob Shell utilise aussi Execute). Ask et Plan peuvent uniquement consulter les règles.

Le premier déclencheur est `system.wake` : un réveil réel du système macOS.
Le déverrouillage d’écran et la sortie de veille de l’affichage ne le déclenchent pas.
Les durées sont en secondes ; une durée minimale de veille de zéro accepte aussi
un réveil dont la durée est inconnue. Le délai entre déclenchements et l’option
« une fois » sont facultatifs.

Chaque événement accepté enregistre une copie de la configuration, crée une
conversation `[Wather]nom-AAAA-MM-JJ-HH-MM-SS` dans le fuseau enregistré et lance
le prompt par le même chemin que le chat. Le mode, les permissions et le projet
sont conservés. Le fournisseur de modèle configuré dans Bob Work est utilisé.
Les demandes d’approbation restent accessibles dans la conversation créée.

L’observation ne fait aucun appel au modèle. Bob Work doit rester en cours
d’exécution ; fermer sa fenêtre le laisse dans la barre des menus. Quitter
l’application arrête l’observation. Les événements survenus pendant son arrêt
ne sont pas rejoués. L’observateur ne maintient pas le Mac éveillé.

L’historique distingue les actions en attente, en cours, attendant une approbation,
terminées, échouées, annulées, ignorées et interrompues. Une règle ne lance pas deux
actions simultanées. Une mise en pause ou une modification annule ses lancements
encore en attente. Une action déjà lancée se gère depuis sa conversation.
Une action dont le lancement a été interrompu par un arrêt n’est pas rejouée
automatiquement, pour éviter les effets en double.

## Exemple à tester dans Bob Work

En mode Agent/Orchestrator, avec Edit autorisé (et Execute avec Bob Shell) :

> Crée un watcher actif nommé test-reveil. Au prochain réveil réel de mon Mac,
> quelle que soit la durée de veille, lance une seule fois cette action en mode
> Ask : « Écris WATCHER_OK sur la première ligne, puis indique la date et l’heure
> de l’événement reçu dans le contexte du déclenchement. » Utilise le fuseau
> Europe/Paris, aucun délai entre déclenchements, puis mets le watcher en pause.

Vérifier sa présence et sa configuration dans Watchers. Le bouton **Tester l’action**
exécute réellement le prompt et ouvre une entrée d’historique marquée Test, même si
la règle est en pause. Il ne consomme pas l’option « une fois » et ne valide pas
la réception d’un réveil macOS.

Pour le test réel, utiliser le menu Apple → Suspendre l’activité, puis réveiller
le Mac. Une nouvelle conversation doit contenir `WATCHER_OK`, l’historique doit
pointer vers elle et le watcher doit être en pause. Réveiller une seconde fois
ne doit pas créer de conversation supplémentaire pour ce watcher.

## Vérifications de développement

Depuis `BobDesktop` :

```sh
pnpm --filter macos typecheck
pnpm --filter macos exec vitest run src/views/WatchersView.test.tsx
cargo test --manifest-path apps/macos/src-tauri/Cargo.toml --locked watcher -- --test-threads=1
pnpm --filter macos test:watchers:native
```

Le test natif émet des notifications synthétiques dans un processus isolé et ne
met pas le Mac en veille. Il vérifie le raccordement AppKit, l’absence de
déclenchement pour l’affichage seul et la déduplication des réveils.

Le helper Bob Shell se vérifie sans session réelle avec :

```sh
python3 -m unittest discover -s apps/macos/src-tauri/tests -p test_watchers_helper.py -v
```

Vérifications effectuées le 2 novembre 2026 : les 10 tests Rust ciblés, les 6 tests
de la vue Watchers, les 5 tests du helper et le test natif passent. Le contrôle
TypeScript et le build macOS passent également. La suite TypeScript complète
compte 594 succès et un échec hors Watchers dans `PluginsView.test.tsx` (champ de
recherche de composants absent). La suite Agno n’a pas pu démarrer : le registre
accessible ne fournit pas la dépendance existante `annotated-types==0.8.0` du
fichier verrouillé. Le test avec une vraie mise en veille et un appel au modèle
reste à effectuer dans l’application avec l’exemple ci-dessus.
