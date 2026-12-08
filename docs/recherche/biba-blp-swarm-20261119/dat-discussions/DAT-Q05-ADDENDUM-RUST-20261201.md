# DAT Q05 — Diagnostic terminal de la préparation native

Le DAT initial retient la préparation Web native comme premier pilote. Cet
incrément porte sur la finalisation d’un tour par le worker Rust et sa relecture
dans le dialogue. La finalisation pouvait enregistrer `failed` sans diagnostic
si son appelant transmettait une valeur vide. L’état enregistré comporte désormais
le code `preparation-call-failed` dans ce cas. Le moteur conserve le code précis
fourni par l’appelant et rend le verdict terminal d’origine au rejeu.

Le contrôle de régression `worker_finish_persists_a_nonempty_failure_diagnostic`
exerce le chemin moteur avec un fournisseur inerte. Il couvre un diagnostic blanc,
un diagnostic précis, la relecture du dialogue et un rejeu portant un autre code.
L’assertion vérifie aussi l’absence de réponse candidate dans le dialogue.

Le diagnostic est une donnée du dialogue que le client peut relire. La
qualification sur l’interface installée reste à établir. Le propriétaire du
parcours garde la qualification des autres frontières Q05.
