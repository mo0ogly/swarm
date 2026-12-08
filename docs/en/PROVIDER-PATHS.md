# Choose a provider path

[Français](../architecture/PROVIDER-PATHS.md)

| Need | Path | Limit |
| --- | --- | --- |
| Launch an agent in a native mission | Use a CLI provider supported by native launch. | Selecting an active API connection is refused with `agent-api-provider-execution-unported`. There is no automatic CLI fallback. |
| Prepare text with an API connection | The preparation worker checks send authorization, then uses the admitted request’s JSON or SSE HTTP transport. | The result belongs to the preparation turn. This path starts no agent in a native mission. |
| Check an API connection manually | The connection probe in Admin makes a separate JSON HTTP request and returns a diagnostic. | The result applies to that probe. Future account availability and native launch admission still require verification. |

Sources and contract: [Launch guard](../../rust/crates/swarm-engine/src/provider_connection_catalogue.rs) · [Preparation worker](../../rust/crates/swarm-cli/src/preparation_worker.rs) · [Admin probe](../../rust/crates/swarm-web/src/service/api_connection_probe.rs) · [Provider resolution](NATIVE-PROVIDER-RESOLUTION.md).
