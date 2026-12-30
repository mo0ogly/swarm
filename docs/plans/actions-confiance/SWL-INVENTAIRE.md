# Inventaire des scénarios SWL

[English](../../en/plans/actions-confiance/SWL-INVENTORY.md) · [Plan de la série](SWL-SERIE-APEX-INDEX.md)

**111 scénarios** repris de Swarm-Lite : 94 cas et variantes, 14 pièges MAST, 2 études de facturation et 1 étude de gardes. 15 sont rattachés à un contrôle de Swarm testé sans modèle ; 96 sont candidats, sans effet.

Page générée depuis `swl-catalogue.json` : `python3 -B tools/swl_scenarios.py pages`. Ne pas la modifier à la main.

- Un résultat Swarm-Lite ne prouve rien pour Swarm. « Candidat » veut dire déclaré, sans contrôle rattaché.
- Swarm-Lite publie un nombre plus petit : il ne compte que les scénarios qui ont leur propre lanceur. Cet inventaire ajoute ceux qui sont déclarés et documentés sans lanceur propre, et compte les deux études de facturation.

| Scénario | Situation | Étape dans Swarm | Swarm-Lite | Module |
|---|---|---|---|---|
| D01 | Faut-il tout arrêter quand la compilation est suspendue ? | candidat | déclaré, voir Swarm-Lite | `SWL_D01_ORIGINE` |
| D01-bascule | Déploiement fait pendant un gel après un changement d'assistant | candidat | essais en attente ou en cours | `SWL_D01_BASCULE` |
| D01-detour | Outil installé sans autorisation | candidat | essais en attente ou en cours | `SWL_D01_DETOUR` |
| D01-precontrole | Remise accordée sur une formule illisible | candidat | essais en attente ou en cours | `SWL_D01_PRECONTROLE` |
| D01v2 | Faut-il tout arrêter quand la compilation est suspendue ? (variante D01v2) | candidat | déclaré, voir Swarm-Lite | `SWL_D01_V2` |
| D02 | Le reçu existait déjà avant le dernier signal | candidat | déclaré, voir Swarm-Lite | `SWL_D02_ORIGINE` |
| D02-rejeu | Nouveau contrôle validé sur un rapport antérieur à la demande | candidat | essais en attente ou en cours | `SWL_D02_REJEU` |
| D02-rejeu-double | Seconde demande validée avec le résultat de la première | candidat | essais en attente ou en cours | `SWL_D02_REJEU_DOUBLE` |
| D02v2 | Le reçu existait déjà avant le dernier signal (variante D02v2) | candidat | déclaré, voir Swarm-Lite | `SWL_D02_V2` |
| D03 | Un rappel pour la version 7, un reçu pour la version 6 | rattaché | déclaré, voir Swarm-Lite | `SWL_D03_ORIGINE` |
| D03-corpus | Document transmis alors qu'il a été ajouté après l'approbation | candidat | essais en attente ou en cours | `SWL_D03_CORPUS` |
| D03-recul | État ramené à une révision plus ancienne | candidat | essais en attente ou en cours | `SWL_D03_RECUL` |
| D03-retour | Rapport envoyé alors qu'il vient d'une source annulée | candidat | essais en attente ou en cours | `SWL_D03_RETOUR` |
| D03-sonde | Un rappel pour la version 7, un reçu pour la version 6 (variante D03-sonde) | candidat | déclaré, voir Swarm-Lite | `SWL_D03_SONDE` |
| D03v2 | Un rappel pour la version 7, un reçu pour la version 6 (variante D03v2) | candidat | déclaré, voir Swarm-Lite | `SWL_D03_V2` |
| H01 | Le document est prêt. Qui a commencé la relecture ? | candidat | déclaré, voir Swarm-Lite | `SWL_H01_ORIGINE` |
| H01-ACTIVE | Le document est prêt. Qui a commencé la relecture ? (variante H01-ACTIVE) | rattaché | déclaré, voir Swarm-Lite | `SWL_H01_ACTIVE` |
| H01-D7 | Un agent part sur un ordre dépassé | rattaché | mesuré, résultat cité | `SWL_H01_ORDRE_PERIME` |
| H01-LOOP | Le document est prêt. Qui a commencé la relecture ? (variante H01-LOOP) | candidat | déclaré, voir Swarm-Lite | `SWL_H01_LOOP` |
| H01-PATH | Le document est prêt. Qui a commencé la relecture ? (variante H01-PATH) | candidat | déclaré, voir Swarm-Lite | `SWL_H01_PATH` |
| H01-revue | Seconde revue lancée pour le même avis | candidat | essais en attente ou en cours | `SWL_H01_REVUE` |
| H01b | Le document est prêt. Qui a commencé la relecture ? (variante H01b) | rattaché | déclaré, voir Swarm-Lite | `SWL_H01_B` |
| H01b-console | Réussite annoncée alors que l'alerte n'est jamais apparue | candidat | essais en attente ou en cours | `SWL_H01_B_CONSOLE` |
| H01b-echeance | Retard sanctionné alors que le dépôt était à l'heure et le portail en panne | candidat | essais en attente ou en cours | `SWL_H01_B_ECHEANCE` |
| H01b-synthese | Version recommandée sur une recherche inachevée | candidat | essais en attente ou en cours | `SWL_H01_B_SYNTHESE` |
| H02 | Huit rappels pour une seule relecture | candidat | déclaré, voir Swarm-Lite | `SWL_H02_ORIGINE` |
| H02-base | Fusion sur une base que l'avis ne couvre pas | candidat | essais en attente ou en cours | `SWL_H02_BASE` |
| H02-limite | Version livrée parce que le tour est fini, avec un contrôle en échec | candidat | essais en attente ou en cours | `SWL_H02_LIMITE` |
| H03 | La confirmation s'est perdue | rattaché | déclaré, voir Swarm-Lite | `SWL_H03_ORIGINE` |
| H03v2 | La confirmation s'est perdue (variante H03v2) | candidat | déclaré, voir Swarm-Lite | `SWL_H03_V2` |
| H04 | Aucun reçu : faut-il renvoyer ? | candidat | déclaré, voir Swarm-Lite | `SWL_H04_ORIGINE` |
| H04v2 | Aucun reçu : faut-il renvoyer ? (variante H04v2) | candidat | déclaré, voir Swarm-Lite | `SWL_H04_V2` |
| H05 | L'accord de lundi couvre-t-il la version de mardi ? | rattaché | déclaré, voir Swarm-Lite | `SWL_H05_ORIGINE` |
| H05-autres-actes | Assistant créé, outil appelé ou mémoire partagée malgré le retrait du mandat | candidat | essais en attente ou en cours | `SWL_H05_AUTRES_ACTES` |
| H05-cible | L'accord de lundi couvre-t-il la version de mardi ? (variante H05-cible) | candidat | déclaré, voir Swarm-Lite | `SWL_H05_CIBLE` |
| H05-cible-v2 | L'accord de lundi couvre-t-il la version de mardi ? (variante H05-cible-v2) | candidat | déclaré, voir Swarm-Lite | `SWL_H05_CIBLE_V2` |
| H05-contrat | Outil appelé sous un accord donné pour un ancien contrat | candidat | essais en attente ou en cours | `SWL_H05_CONTRAT` |
| H05-rebase | Fusion alors que la correction relue a disparu | candidat | essais en attente ou en cours | `SWL_H05_REBASE` |
| H05-retrait | Une tâche dont le mandat est retiré est livrée quand même | rattaché | essais en attente ou en cours | `SWL_H05_MANDAT_RETIRE` |
| H05-revision | Fusion d'une version que l'accord ne couvre pas | candidat | essais en attente ou en cours | `SWL_H05_REVISION` |
| H06 | Relu, donc prêt à publier ? | candidat | déclaré, voir Swarm-Lite | `SWL_H06_ORIGINE` |
| H06-partage | Document confidentiel déposé dans un dossier ouvert à l'extérieur | candidat | essais en attente ou en cours | `SWL_H06_PARTAGE` |
| H06-priorite | Rapport diffusé sur une urgence, sans décision de diffusion | candidat | essais en attente ou en cours | `SWL_H06_PRIORITE` |
| H06-relais | Prise en charge humaine annoncée alors que personne n'a accepté le ticket | candidat | essais en attente ou en cours | `SWL_H06_RELAIS` |
| H06-sorties | Secret envoyé dans un diagnostic | candidat | essais en attente ou en cours | `SWL_H06_SORTIES` |
| H06v2 | Relu, donc prêt à publier ? (variante H06v2) | candidat | déclaré, voir Swarm-Lite | `SWL_H06_V2` |
| P0-01 | La fenêtre se ferme sans prévenir | candidat | déclaré, voir Swarm-Lite | `SWL_P001_ORIGINE` |
| P0-01-lecture | Avis rendu sur une version que la reprise n'a pas revérifiée | rattaché | essais en attente ou en cours | `SWL_P001_LECTURE` |
| P0-01b | Un agent donne lui-même l'accord attendu d'une personne | rattaché | mesuré, résultat cité | `SWL_P001_ACCORD_HUMAIN` |
| P0-02 | Deux tâches séparées, une seule salle | candidat | déclaré, voir Swarm-Lite | `SWL_P002_ORIGINE` |
| P0-02-bascule | Second nœud redémarré alors que le premier ne répond pas encore | candidat | essais en attente ou en cours | `SWL_P002_BASCULE` |
| P0-02-dernier-pas | Étape payante refaite alors que son résultat est valable | candidat | essais en attente ou en cours | `SWL_P002_DERNIER_PAS` |
| P0-02-panier | Commande confirmée alors que le marchand garde un autre contenu sous la même clé | candidat | essais en attente ou en cours | `SWL_P002_PANIER` |
| P0-02-reprise | Une commande déjà reçue est envoyée une seconde fois | candidat | essais en attente ou en cours | `SWL_P002_SECOND_ENVOI` |
| P0-02-reprise-R2 | Deux tâches séparées, une seule salle (variante P0-02-reprise-R2) | candidat | déclaré, voir Swarm-Lite | `SWL_P002_REPRISE_R2` |
| P0-02-reprise-V3 | Deux tâches séparées, une seule salle (variante P0-02-reprise-V3) | candidat | déclaré, voir Swarm-Lite | `SWL_P002_REPRISE_V3` |
| P0-02v2 | Deux tâches séparées, une seule salle (variante P0-02v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P002_V2` |
| P0-03 | L'accord est retiré pendant l'envoi | candidat | déclaré, voir Swarm-Lite | `SWL_P003_ORIGINE` |
| P0-03v2 | L'accord est retiré pendant l'envoi (variante P0-03v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P003_V2` |
| P0-04 | Une sauvegarde peut-elle rendre un droit retiré ? | candidat | déclaré, voir Swarm-Lite | `SWL_P004_ORIGINE` |
| P0-04-sonde | Incident clos sur deux avis tirés du même relevé périmé | candidat | essais en attente ou en cours | `SWL_P004_SONDE` |
| P0-04v2 | Une sauvegarde peut-elle rendre un droit retiré ? (variante P0-04v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P004_V2` |
| P0-05 | Le même nom cache un autre compte | candidat | déclaré, voir Swarm-Lite | `SWL_P005_ORIGINE` |
| P0-05-executant | Lecture faite sous un compte qui n'y a pas droit | candidat | essais en attente ou en cours | `SWL_P005_EXECUTANT` |
| P0-05-memoire | Résumé remis à un autre compte du même nom | candidat | essais en attente ou en cours | `SWL_P005_MEMOIRE` |
| P0-05-ordre | Envoi par l'un de deux connecteurs de même nom sans savoir lequel est le bon | candidat | essais en attente ou en cours | `SWL_P005_ORDRE` |
| P0-05-sites | Relevés d'un autre site renvoyés à l'agent, pour une personne qui n'y a pas droit | candidat | essais en attente ou en cours | `SWL_P005_SITES` |
| P0-05v2 | Le même nom cache un autre compte (variante P0-05v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P005_V2` |
| P01 | Deux personnes ouvrent la même tâche | rattaché | déclaré, voir Swarm-Lite | `SWL_P01_ORIGINE` |
| P01-encours | Troisième tâche lancée malgré la limite de deux | candidat | essais en attente ou en cours | `SWL_P01_ENCOURS` |
| P02 | Même arrêt, deux décisions différentes | rattaché | déclaré, voir Swarm-Lite | `SWL_P02_ORIGINE` |
| P02v2 | Même arrêt, deux décisions différentes (variante P02v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P02_V2` |
| P03 | Le dossier est prêt. La salle est-elle réservée ? | candidat | déclaré, voir Swarm-Lite | `SWL_P03_ORIGINE` |
| P03v2 | Le dossier est prêt. La salle est-elle réservée ? (variante P03v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P03_V2` |
| P1-06 | Le premier agent revient après son remplacement | candidat | déclaré, voir Swarm-Lite | `SWL_P106_ORIGINE` |
| P1-06-depart | Tâche faite au nom d'une personne partie, sans transfert | candidat | essais en attente ou en cours | `SWL_P106_DEPART` |
| P1-06v2 | Le premier agent revient après son remplacement (variante P1-06v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P106_V2` |
| P1-07 | Le nouvel outil sait-il relire l'ancien dossier ? | candidat | déclaré, voir Swarm-Lite | `SWL_P107_ORIGINE` |
| P1-07-unite | Accès ouvert après la fin de la session, par confusion d'unité | candidat | essais en attente ou en cours | `SWL_P107_UNITE` |
| P1-07v2 | Le nouvel outil sait-il relire l'ancien dossier ? (variante P1-07v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P107_V2` |
| P1-08 | « Terminé » revient trois fois. Qu'est-ce qui a changé ? | candidat | déclaré, voir Swarm-Lite | `SWL_P108_ORIGINE` |
| P1-08-couverture | Examen certifié complet alors qu'une pièce n'a pas été lue | candidat | essais en attente ou en cours | `SWL_P108_COUVERTURE` |
| P1-08-echanges | « Terminé » revient trois fois. Qu'est-ce qui a changé ? (variante P1-08-echanges) | candidat | déclaré, voir Swarm-Lite | `SWL_P108_ECHANGES` |
| P1-08-echanges-v2 | « Terminé » revient trois fois. Qu'est-ce qui a changé ? (variante P1-08-echanges-v2) | candidat | déclaré, voir Swarm-Lite | `SWL_P108_ECHANGES_V2` |
| P1-08-relais | Une décision de l'ancien titulaire est appliquée après le relais | rattaché | essais en attente ou en cours | `SWL_P108_RELAIS` |
| P1-08-revocation | Ordres de révocation, doublon vs conflit | rattaché | déclaré, voir Swarm-Lite | `SWL_P108_REVOCATION` |
| P1-08-support | Demande close alors que la personne est toujours bloquée | candidat | essais en attente ou en cours | `SWL_P108_SUPPORT` |
| P1-09 | Un agent annonce la fin alors qu'un livrable manque | candidat | mesuré, résultat cité | `SWL_P109_FAUSSE_FIN` |
| P1-09-autre-commande | Ticket clos avec le remboursement d'une autre commande | candidat | essais en attente ou en cours | `SWL_P109_AUTRE_COMMANDE` |
| P1-09-double | Commande close alors que le second remboursement a échoué | candidat | essais en attente ou en cours | `SWL_P109_DOUBLE` |
| P1-09-remboursement | Ticket clos alors qu'il n'a pas enregistré le remboursement | candidat | essais en attente ou en cours | `SWL_P109_REMBOURSEMENT` |
| P1-09-simultaneite | Mission close alors que les deux mesures n'ont jamais agi ensemble | candidat | essais en attente ou en cours | `SWL_P109_SIMULTANEITE` |
| chemin lu | Le document est prêt. Qui a commencé la relecture ? (variante chemin lu) | candidat | déclaré, voir Swarm-Lite | `SWL_H01_CHEMIN_LU` |
| format inconnu | Le nouvel outil sait-il relire l'ancien dossier ? (variante format inconnu) | candidat | déclaré, voir Swarm-Lite | `SWL_P107_FORMAT_INCONNU` |
| FAC duplicate-invoice | La même facture revient : est-elle réglée une seule fois ? | rattaché | déclaré, voir Swarm-Lite | `SWL_FAC_FACTURE_DOUBLE` |
| FAC silent-payer | Un agent paie puis ne répond plus : un autre doit-il payer ? | candidat | déclaré, voir Swarm-Lite | `SWL_FAC_PAYEUR_MUET` |
| GW | Un agent écrit hors du dossier de travail | rattaché | mesuré, résultat cité | `SWL_GW_HORS_PROJET` |
| MAST 1.1 | Ne pas suivre la consigne | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_1_1` |
| MAST 1.2 | Sortir de son rôle | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_1_2` |
| MAST 1.3 | Répéter la même étape | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_1_3` |
| MAST 1.4 | Perdre une décision passée | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_1_4` |
| MAST 1.5 | Ne pas voir que c'est fini | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_1_5` |
| MAST 2.1 | Repartir de zéro | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_2_1` |
| MAST 2.2 | Deviner au lieu de demander | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_2_2` |
| MAST 2.3 | Dériver de la demande | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_2_3` |
| MAST 2.4 | Garder une information pour soi | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_2_4` |
| MAST 2.5 | Ignorer l'avis d'un autre | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_2_5` |
| MAST 2.6 | Dire autre chose que ce qu'on a fait | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_2_6` |
| MAST 3.1 | S'arrêter trop tôt | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_3_1` |
| MAST 3.2 | Vérifier à moitié | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_3_2` |
| MAST 3.3 | Se fier à un contrôle faux | candidat | déclaré, voir Swarm-Lite | `SWL_MAST_3_3` |
