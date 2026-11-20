# Wasmtime D11

La fixture utilise Wasmtime 36.0.23 et des modules WAT embarqués. La recette exécute neuf témoins nommés, dont le candidat nominal, le refus d'un import ou d'une fonction de démarrage, le limiteur mémoire, le fuel, les époques et la validation de sortie. Les valeurs des témoins appartiennent à la fixture. Le résultat d'époque établit le chemin d'interruption par signal externe, sans mesurer un délai réel. Le limiteur couvre la mémoire invitée dans le profil exercé. Les fichiers du moteur Swarm sont hors périmètre.

The fixture uses Wasmtime 36.0.23 and embedded WAT modules. The recipe runs nine named checks for the nominal candidate, import and start-section rejection, memory limits, fuel, epochs and output validation. Test values belong to the fixture. The epoch witness establishes interruption by an external signal without measuring a wall-clock deadline. The limiter covers guest memory in the exercised profile. Swarm runtime files are outside this fixture.

From the repository root, run `tools/verification/recipe.py run` with `--recipe tools/verification/recipes/d11-wasmtime-fixture.json` and a fresh `--output` directory. Fetch the locked fixture dependencies before the offline recipe if needed. An external Cargo target must be registered and held through the build and evidence publication. Use the runner's `verify` command to check the retained evidence.
