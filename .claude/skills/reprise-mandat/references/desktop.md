# Redémarrage complet sur banc isolé

La recette distingue trois questions. L’interface et son serveur ont-ils redémarré ? Qui a produit le reçu de lecture ? Le fil authentifié a-t-il poursuivi sa tâche ? Le vérificateur hors ligne ne peut répondre positivement qu’aux deux premières.

## Avant la recette

Réserver une instance de laboratoire explicitement attribuée. Refuser tout partage avec le profil de travail, son serveur, ses identifiants, ses bus ou son affichage. Isoler les espaces de noms Linux, le réseau, les fichiers temporaires et le dossier utilisateur. Contrôler le lanceur et les empreintes des trois fichiers installés avant et après. Ne viser aucun PID fourni par l’opérateur. Le conducteur ne peut interrompre que son propre enfant isolé après un témoin positif. Il doit constater la disparition du groupe entier avant la seconde ouverture. Un arrêt involontaire en exploitation relève du [protocole de trace](trace-reprise.md).

## Rapprocher les pièces

Le conducteur produit un journal JSONL continu. Le premier événement controller contient fresh, profile (périphérique et inode), binaries (chemins et SHA-256), ns (pid, net, ipc, mnt, user). Pour chaque génération, contrôler isolated, started, visible (fenêtre liée au processus et serveur identifié), checkpoint puis exited et reaped. En seconde génération receipt remplace checkpoint. Le dernier événement est complete. Les temps monotones sont en nanosecondes. Vérifier indépendamment la provenance des pièces, l’absence de travail concurrent et les mesures de confinement. Les identifiants de namespaces recyclés donnent une trace insuffisante. Un PID local peut se répéter.

Utiliser le reçu JSON de l’observateur et les valeurs attendues prises dans le mandat, le résultat source vérifié et les fichiers installés. Ne pas les déduire du journal à contrôler.

```sh
python3 -IB scripts/desktop_restart.py --trace "$TRACE" --receipt "$RECEIPT" \
  --task "$TASK" --revision "$REV" --step "$STEP" --recipe "$RECIPE" \
  --sha256 "$INPUT_SHA256" --desktop "$CLIENT_SHA256" --server "$SERVER_SHA256" --assets "$ASAR_SHA256"
```

Le contrôle lit uniquement les fichiers indiqués. Le code 2 signale un refus avant remise. Conserver les originaux et examiner la cause. Une absence de reçu ne justifie aucun rejeu. Le code 0 confirme la cohérence de la trace et du reçu de fixture-observer. Il ne garantit ni l’authenticité du journal ni une absence de double effet hors du banc.

## Lever la réserve sur le fil

Retrouver dans le parcours public du client isolé le même fil et la même révision, le travail resté ouvert, le déclencheur du nouveau tour sans message humain ni Stop, sa première action utile et un reçu unique visible chez le demandeur. Sans ces témoins, conserver native_thread=unverified. Ne jamais copier le profil de travail pour faciliter cet essai.
