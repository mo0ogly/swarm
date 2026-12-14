# Reading a retained Rust result after interruption

The coordinator selects a target repository recipe and a private, trusted, quiescent external evidence directory. This command launches neither Cargo nor an agent. Use Python from the original recipe environment. The trusted verifier is the adjacent `recipe.py`. No evidence code is imported.

```sh
python3 -B tools/verification/rust_recipe_readback.py --root "$ROOT" \
  --recipe "$ROOT/tools/verification/recipes/$RECIPE.json" --evidence "$EVIDENCE"
```

The supported contract has a single `build_storage.py external-run -- test` step with `--lib`, an empty recipe environment and expected stdout listing the test count, summary and each name. The command compares verified artifacts, declared inputs, Python launcher, arguments and libtest lines. Each name must match fully or as a unique module suffix separated by `::`. Only `DECLARED_MATCH` exits zero. Even then `execution_authorized` stays false.

| State | Coordinator action |
|---|---|
| ABSENT, INCOMPLETE | Check the producer and its status. Avoid duplicate work. |
| OTHER_RECIPE, RUNNER_CHANGED, INPUTS_CHANGED | Recover the precise revision and inspect drift. |
| RECORDED_FAILURE, INVALID | Preserve the evidence and diagnose the failure. |
| DECLARED_MATCH | Submit the match and build context for review. |

Missing JSON, output errors and unknown states must also block reuse. Observations establish no provenance, Cargo profile, dependency equivalence, process ownership, acceptance or delivery. Inputs must stay stable during readback. Never read untrusted archives.

[Français](RUST-RECIPE-READBACK.md)
