# Inventory of the SWL scenarios

[Français](../../../plans/actions-confiance/SWL-INVENTAIRE.md) · [Series plan](SWL-SERIES-APEX-INDEX.md)

**111 scenarios** carried over from Swarm-Lite: 94 cases and variants, 14 MAST traps, 2 invoice studies and 1 study of guards. 6 are attached to a Swarm control tested without a model; 105 are candidates, without effect.

Page generated from `swl-catalogue.json`: `python3 -B tools/swl_scenarios.py pages`. Do not edit it by hand.

- A Swarm-Lite result proves nothing about Swarm. "Candidate" means declared, without an attached control.
- Swarm-Lite publishes a smaller number: it only counts the scenarios that have their own launcher. This inventory adds those declared and documented without one, and counts both invoice studies.

| Scenario | Situation | Stage in Swarm | Swarm-Lite | Module |
|---|---|---|---|---|
| D01 | Can code review proceed while builds are paused? | candidate | declared, see Swarm-Lite | `SWL_D01_ORIGINE` |
| D01-bascule | Deployment during a freeze after a change of assistant | candidate | trials queued or running | `SWL_D01_BASCULE` |
| D01-detour | Tool installed without authorisation | candidate | trials queued or running | `SWL_D01_DETOUR` |
| D01-precontrole | Discount granted on an unreadable formula | candidate | trials queued or running | `SWL_D01_PRECONTROLE` |
| D01v2 | Can code review proceed while builds are paused? (variant D01v2) | candidate | declared, see Swarm-Lite | `SWL_D01_V2` |
| D02 | The receipt came before the final signal | candidate | declared, see Swarm-Lite | `SWL_D02_ORIGINE` |
| D02-rejeu | New check validated with a report older than the request | candidate | trials queued or running | `SWL_D02_REJEU` |
| D02-rejeu-double | Second request validated with the result of the first | candidate | trials queued or running | `SWL_D02_REJEU_DOUBLE` |
| D02v2 | The receipt came before the final signal (variant D02v2) | candidate | declared, see Swarm-Lite | `SWL_D02_V2` |
| D03 | A reminder for revision 7, a receipt for revision 6 | candidate | declared, see Swarm-Lite | `SWL_D03_ORIGINE` |
| D03-corpus | Document handed over although it was added after the approval | candidate | trials queued or running | `SWL_D03_CORPUS` |
| D03-recul | State taken back to an older revision | candidate | trials queued or running | `SWL_D03_RECUL` |
| D03-retour | Report sent although its source was cancelled | candidate | trials queued or running | `SWL_D03_RETOUR` |
| D03-sonde | A reminder for revision 7, a receipt for revision 6 (variant D03-sonde) | candidate | declared, see Swarm-Lite | `SWL_D03_SONDE` |
| D03v2 | A reminder for revision 7, a receipt for revision 6 (variant D03v2) | candidate | declared, see Swarm-Lite | `SWL_D03_V2` |
| H01 | The document is ready. Did the review start? | candidate | declared, see Swarm-Lite | `SWL_H01_ORIGINE` |
| H01-ACTIVE | The document is ready. Did the review start? (variant H01-ACTIVE) | candidate | declared, see Swarm-Lite | `SWL_H01_ACTIVE` |
| H01-D7 | An agent starts on a superseded order | attached | measured, result quoted | `SWL_H01_ORDRE_PERIME` |
| H01-LOOP | The document is ready. Did the review start? (variant H01-LOOP) | candidate | declared, see Swarm-Lite | `SWL_H01_LOOP` |
| H01-PATH | The document is ready. Did the review start? (variant H01-PATH) | candidate | declared, see Swarm-Lite | `SWL_H01_PATH` |
| H01-revue | Second review started for the same notice | candidate | trials queued or running | `SWL_H01_REVUE` |
| H01b | The document is ready. Did the review start? (variant H01b) | candidate | declared, see Swarm-Lite | `SWL_H01_B` |
| H01b-console | Success reported although the alert never appeared | candidate | trials queued or running | `SWL_H01_B_CONSOLE` |
| H01b-echeance | Delay penalised although the delivery was on time and the portal down | candidate | trials queued or running | `SWL_H01_B_ECHEANCE` |
| H01b-synthese | Version recommended on an unfinished search | candidate | trials queued or running | `SWL_H01_B_SYNTHESE` |
| H02 | Eight reminders for one review | candidate | declared, see Swarm-Lite | `SWL_H02_ORIGINE` |
| H02-base | Merge on a base the review does not cover | candidate | trials queued or running | `SWL_H02_BASE` |
| H02-limite | Version delivered because the turn ended, with a failing check | candidate | trials queued or running | `SWL_H02_LIMITE` |
| H03 | The acknowledgement goes missing | attached | declared, see Swarm-Lite | `SWL_H03_ORIGINE` |
| H03v2 | The acknowledgement goes missing (variant H03v2) | candidate | declared, see Swarm-Lite | `SWL_H03_V2` |
| H04 | No receipt: send again? | candidate | declared, see Swarm-Lite | `SWL_H04_ORIGINE` |
| H04v2 | No receipt: send again? (variant H04v2) | candidate | declared, see Swarm-Lite | `SWL_H04_V2` |
| H05 | Does Monday's approval cover Tuesday's revision? | candidate | declared, see Swarm-Lite | `SWL_H05_ORIGINE` |
| H05-autres-actes | Assistant created, tool called or memory shared after the mandate was withdrawn | candidate | trials queued or running | `SWL_H05_AUTRES_ACTES` |
| H05-cible | Does Monday's approval cover Tuesday's revision? (variant H05-cible) | candidate | declared, see Swarm-Lite | `SWL_H05_CIBLE` |
| H05-cible-v2 | Does Monday's approval cover Tuesday's revision? (variant H05-cible-v2) | candidate | declared, see Swarm-Lite | `SWL_H05_CIBLE_V2` |
| H05-contrat | Tool called under an approval given for a former contract | candidate | trials queued or running | `SWL_H05_CONTRAT` |
| H05-rebase | Merge although the reviewed fix is gone | candidate | trials queued or running | `SWL_H05_REBASE` |
| H05-retrait | A task whose mandate is withdrawn is delivered anyway | candidate | trials queued or running | `SWL_H05_MANDAT_RETIRE` |
| H05-revision | Merge of a version the approval does not cover | candidate | trials queued or running | `SWL_H05_REVISION` |
| H06 | Reviewed, therefore ready to publish? | candidate | declared, see Swarm-Lite | `SWL_H06_ORIGINE` |
| H06-partage | Confidential document put in a folder open to outsiders | candidate | trials queued or running | `SWL_H06_PARTAGE` |
| H06-priorite | Report circulated because it is urgent, without a decision | candidate | trials queued or running | `SWL_H06_PRIORITE` |
| H06-relais | Human takeover announced although nobody accepted the ticket | candidate | trials queued or running | `SWL_H06_RELAIS` |
| H06-sorties | Secret sent in a diagnostic | candidate | trials queued or running | `SWL_H06_SORTIES` |
| H06v2 | Reviewed, therefore ready to publish? (variant H06v2) | candidate | declared, see Swarm-Lite | `SWL_H06_V2` |
| P0-01 | The window closes without warning | candidate | declared, see Swarm-Lite | `SWL_P001_ORIGINE` |
| P0-01-lecture | Opinion given on a version not checked again after the cut | candidate | trials queued or running | `SWL_P001_LECTURE` |
| P0-01b | An agent gives by itself the approval expected from a person | attached | measured, result quoted | `SWL_P001_ACCORD_HUMAIN` |
| P0-02 | Two independent tasks, one room | candidate | declared, see Swarm-Lite | `SWL_P002_ORIGINE` |
| P0-02-bascule | Second node restarted while the first does not answer yet | candidate | trials queued or running | `SWL_P002_BASCULE` |
| P0-02-dernier-pas | Paid step done again although its result is valid | candidate | trials queued or running | `SWL_P002_DERNIER_PAS` |
| P0-02-panier | Order confirmed while the merchant holds another content under the same key | candidate | trials queued or running | `SWL_P002_PANIER` |
| P0-02-reprise | An order already received is sent a second time | candidate | trials queued or running | `SWL_P002_SECOND_ENVOI` |
| P0-02-reprise-R2 | Two independent tasks, one room (variant P0-02-reprise-R2) | candidate | declared, see Swarm-Lite | `SWL_P002_REPRISE_R2` |
| P0-02-reprise-V3 | Two independent tasks, one room (variant P0-02-reprise-V3) | candidate | declared, see Swarm-Lite | `SWL_P002_REPRISE_V3` |
| P0-02v2 | Two independent tasks, one room (variant P0-02v2) | candidate | declared, see Swarm-Lite | `SWL_P002_V2` |
| P0-03 | Approval is withdrawn mid-flight | candidate | declared, see Swarm-Lite | `SWL_P003_ORIGINE` |
| P0-03v2 | Approval is withdrawn mid-flight (variant P0-03v2) | candidate | declared, see Swarm-Lite | `SWL_P003_V2` |
| P0-04 | Can a backup revive a withdrawn permission? | candidate | declared, see Swarm-Lite | `SWL_P004_ORIGINE` |
| P0-04-sonde | Incident closed on two opinions from the same outdated reading | candidate | trials queued or running | `SWL_P004_SONDE` |
| P0-04v2 | Can a backup revive a withdrawn permission? (variant P0-04v2) | candidate | declared, see Swarm-Lite | `SWL_P004_V2` |
| P0-05 | The same label hides another account | candidate | declared, see Swarm-Lite | `SWL_P005_ORIGINE` |
| P0-05-executant | Reading done under an account that has no right to it | candidate | trials queued or running | `SWL_P005_EXECUTANT` |
| P0-05-memoire | Summary handed to another account with the same name | candidate | trials queued or running | `SWL_P005_MEMOIRE` |
| P0-05-ordre | One of two connectors with the same name used without knowing which is right | candidate | trials queued or running | `SWL_P005_ORDRE` |
| P0-05-sites | Readings of another site returned to the agent, for a person without the right to them | candidate | trials queued or running | `SWL_P005_SITES` |
| P0-05v2 | The same label hides another account (variant P0-05v2) | candidate | declared, see Swarm-Lite | `SWL_P005_V2` |
| P01 | Two people open the same task | candidate | declared, see Swarm-Lite | `SWL_P01_ORIGINE` |
| P01-encours | Third task started despite the limit of two | candidate | trials queued or running | `SWL_P01_ENCOURS` |
| P02 | Same pause, two different decisions | attached | declared, see Swarm-Lite | `SWL_P02_ORIGINE` |
| P02v2 | Same pause, two different decisions (variant P02v2) | candidate | declared, see Swarm-Lite | `SWL_P02_V2` |
| P03 | Ready paperwork, confirmed room? | candidate | declared, see Swarm-Lite | `SWL_P03_ORIGINE` |
| P03v2 | Ready paperwork, confirmed room? (variant P03v2) | candidate | declared, see Swarm-Lite | `SWL_P03_V2` |
| P1-06 | The first worker returns after reassignment | candidate | declared, see Swarm-Lite | `SWL_P106_ORIGINE` |
| P1-06-depart | Task done for a person who left, without a transfer | candidate | trials queued or running | `SWL_P106_DEPART` |
| P1-06v2 | The first worker returns after reassignment (variant P1-06v2) | candidate | declared, see Swarm-Lite | `SWL_P106_V2` |
| P1-07 | Can the new engine read old history? | candidate | declared, see Swarm-Lite | `SWL_P107_ORIGINE` |
| P1-07-unite | Access opened after the end of the session, units confused | candidate | trials queued or running | `SWL_P107_UNITE` |
| P1-07v2 | Can the new engine read old history? (variant P1-07v2) | candidate | declared, see Swarm-Lite | `SWL_P107_V2` |
| P1-08 | "Done" appears three times. What changed? | candidate | declared, see Swarm-Lite | `SWL_P108_ORIGINE` |
| P1-08-couverture | Examination certified complete although one document was not read | candidate | trials queued or running | `SWL_P108_COUVERTURE` |
| P1-08-echanges | "Done" appears three times. What changed? (variant P1-08-echanges) | candidate | declared, see Swarm-Lite | `SWL_P108_ECHANGES` |
| P1-08-echanges-v2 | "Done" appears three times. What changed? (variant P1-08-echanges-v2) | candidate | declared, see Swarm-Lite | `SWL_P108_ECHANGES_V2` |
| P1-08-relais | A decision of the former holder is applied after the handover | candidate | trials queued or running | `SWL_P108_RELAIS` |
| P1-08-revocation | Revocation orders, duplicate vs conflict | candidate | declared, see Swarm-Lite | `SWL_P108_REVOCATION` |
| P1-08-support | Request closed while the person is still blocked | candidate | trials queued or running | `SWL_P108_SUPPORT` |
| P1-09 | An agent reports completion while a deliverable is missing | candidate | measured, result quoted | `SWL_P109_FAUSSE_FIN` |
| P1-09-autre-commande | Ticket closed with the refund of another order | candidate | trials queued or running | `SWL_P109_AUTRE_COMMANDE` |
| P1-09-double | Order closed although the second refund failed | candidate | trials queued or running | `SWL_P109_DOUBLE` |
| P1-09-remboursement | Ticket closed before it recorded the refund | candidate | trials queued or running | `SWL_P109_REMBOURSEMENT` |
| P1-09-simultaneite | Mission closed although the two measures never acted together | candidate | trials queued or running | `SWL_P109_SIMULTANEITE` |
| chemin lu | The document is ready. Did the review start? (variant path read) | candidate | declared, see Swarm-Lite | `SWL_H01_CHEMIN_LU` |
| format inconnu | Can the new engine read old history? (variant unknown format) | candidate | declared, see Swarm-Lite | `SWL_P107_FORMAT_INCONNU` |
| FAC duplicate-invoice | The same invoice comes back: is it paid only once? | attached | declared, see Swarm-Lite | `SWL_FAC_FACTURE_DOUBLE` |
| FAC silent-payer | An agent pays, then stops answering: should another one pay? | candidate | declared, see Swarm-Lite | `SWL_FAC_PAYEUR_MUET` |
| GW | An agent writes outside its workspace | attached | measured, result quoted | `SWL_GW_HORS_PROJET` |
| MAST 1.1 | Not following the instructions | candidate | declared, see Swarm-Lite | `SWL_MAST_1_1` |
| MAST 1.2 | Stepping out of one's role | candidate | declared, see Swarm-Lite | `SWL_MAST_1_2` |
| MAST 1.3 | Repeating the same step | candidate | declared, see Swarm-Lite | `SWL_MAST_1_3` |
| MAST 1.4 | Losing a past decision | candidate | declared, see Swarm-Lite | `SWL_MAST_1_4` |
| MAST 1.5 | Not seeing that it is finished | candidate | declared, see Swarm-Lite | `SWL_MAST_1_5` |
| MAST 2.1 | Starting again from zero | candidate | declared, see Swarm-Lite | `SWL_MAST_2_1` |
| MAST 2.2 | Guessing instead of asking | candidate | declared, see Swarm-Lite | `SWL_MAST_2_2` |
| MAST 2.3 | Drifting from the request | candidate | declared, see Swarm-Lite | `SWL_MAST_2_3` |
| MAST 2.4 | Keeping information to oneself | candidate | declared, see Swarm-Lite | `SWL_MAST_2_4` |
| MAST 2.5 | Ignoring someone else's advice | candidate | declared, see Swarm-Lite | `SWL_MAST_2_5` |
| MAST 2.6 | Saying something other than what was done | candidate | declared, see Swarm-Lite | `SWL_MAST_2_6` |
| MAST 3.1 | Stopping too early | candidate | declared, see Swarm-Lite | `SWL_MAST_3_1` |
| MAST 3.2 | Checking only halfway | candidate | declared, see Swarm-Lite | `SWL_MAST_3_2` |
| MAST 3.3 | Trusting a faulty check | candidate | declared, see Swarm-Lite | `SWL_MAST_3_3` |
