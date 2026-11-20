# gRPC/Tonic D11

Le test lance un serveur enfant sur une socket Unix privée. Le transport fournit l'identité du pair. Le serveur vérifie le PID attendu par le harnais et la révision du mandat de fixture avant lecture ou enregistrement. Le journal inerte conserve un seul résultat. Le scénario de perte de réponse coupe le processus après synchronisation du journal et relit le résultat par gRPC après redémarrage. L'annulation avant publication est injectée par la fixture. Le test n'établit ni isolation entre processus de même UID, ni TLS distant, ni autorité métier.

The test launches a child server on a private Unix socket. The server checks transport peer credentials and the fixture mandate revision before reading or recording a result. The response-loss witness exits the server after syncing the inert record and reads back the result over gRPC after restarting. The fixture injects cancellation before publication. The checks do not establish same-UID OS isolation, remote TLS or business authorization.

Run `tools/verification/recipe.py run` with `--recipe tools/verification/recipes/d11-tonic-fixture.json` and a fresh `--output` directory. Fetch the locked fixture dependencies before the offline recipe if needed. Register and hold any external Cargo target through the build and evidence publication. Check retained evidence with the runner's `verify` command.
