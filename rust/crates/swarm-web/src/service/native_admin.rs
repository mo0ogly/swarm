//! Protected development landing and shared Admin assets; no filesystem routing.
use super::{response, HttpReply, HttpServiceError};
use http::{header::CONTENT_TYPE, HeaderValue, Method, Request, StatusCode};
/// Exact private resource paths. Unknown/traversal-shaped paths never become IO.
pub(super) fn owns(path: &str) -> bool {
    matches!(path, "/" | "/native-runtime.html" | "/prepare.html") || asset(path).is_some()
}
/// Read-only local browser responses may wait on existing slots; API/POST/body
/// requests cannot use this classification to queue a Root operation.
pub(super) fn resource<B>(r: &Request<B>) -> bool {
    matches!(*r.method(), Method::GET | Method::HEAD) && owns(r.uri().path())
}
/// Compile canonical shared assets directly; bytes are versioned source inputs,
/// not a public directory, credential-bearing runtime file or external resource.
fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    match path {
        "/project-profile.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/project-profile.js"))),
        "/prephase-templates.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/prephase-templates.js"))),
        "/preparation-work-graph.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/preparation-work-graph.js"))),
        "/preparation-work-model.css"=>Some(("text/css; charset=utf-8",include_bytes!("../../../../../web/preparation-work-model.css"))),
        "/preparation-native-sources.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/preparation-native-sources.js"))),
        "/preparation-native-dialogue.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/preparation-native-dialogue.js"))),
        "/prephase-dialogue.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/prephase-dialogue.js"))),
        "/preparation-native.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/preparation-native.js"))),
        "/prephase-decisions.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/prephase-decisions.js"))),
        "/prephase.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/prephase.css"))),
        "/paea.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea.html"))),
        "/paea-payment.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-payment.html"))),
        "/paea-compare.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-compare.html"))),
        "/paea-inspect.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-inspect.html"))),
        "/paea-approval.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-approval.html"))),
        "/paea-linux.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-linux.html"))),
        "/paea-linux.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/paea-linux.js"))),
        "/paea-lab.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-lab.html"))),
        "/paea-effects.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-effects.html"))),
        "/paea-effects.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/paea-effects.js"))),
        "/paea-approval-form.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/paea-approval-form.js"))),
        "/paea-consent.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/paea-consent.html"))),
        "/paea-consent.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/paea-consent.js"))),
        "/paea-lab.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/paea-lab.js"))),
        "/paea.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/paea.js"))),
        "/paea.css"=>Some(("text/css; charset=utf-8",include_bytes!("../../../../../web/paea.css"))),
        "/paea-examples/v1/payment-document.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/payment-document.json"))),
        "/paea-examples/v1/payment-receipt.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/payment-receipt.json"))),
        "/paea-examples/v1/git-document.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/git-document.json"))),
        "/paea-examples/v1/payment-approval.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/payment-approval.json"))),
        "/paea-examples/v1/git-approval.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/git-approval.json"))),
        "/paea-examples/v1/git-receipt.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/git-receipt.json"))),
        "/paea-examples/v1/payment-registry.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/payment-registry.json"))),
        "/paea-examples/v1/payment-request.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/payment-request.json"))),
        "/paea-examples/v1/payment-after.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/payment-after.json"))),
        "/paea-examples/v1/git-after.json"=>Some(("application/json; charset=utf-8",include_bytes!("../../../../../web/paea-examples/v1/git-after.json"))),
        "/security-proofs.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/security-proofs.html"))),
        "/security-proofs.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/security-proofs.js"))),
        "/security-proofs.css"=>Some(("text/css; charset=utf-8",include_bytes!("../../../../../web/security-proofs.css"))),
        "/trust-actions.html"=>Some(("text/html; charset=utf-8",include_bytes!("../../../../../web/trust-native.html"))),
        "/trust-native.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/trust-native.js"))),
        "/trust-confidentiality.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/trust-confidentiality.js"))),
        "/trust-native.css"=>Some(("text/css; charset=utf-8",include_bytes!("../../../../../web/trust-native.css"))),

        "/cockpit.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/cockpit.css"))),
        "/cockpit-ux.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/cockpit-ux.css"))),
        "/agent-terminal.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/agent-terminal.css"))),
        "/log-console.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/log-console.css"))),
        "/product-views.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/product-views.css"))),
        "/mission.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/mission.css"))),
        "/pilotage.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/pilotage.css"))),
        "/conduite.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/conduite.css"))),
        "/graph.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/graph.css"))),
        "/plan.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/plan.css"))),
        "/assistant.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/assistant.css"))),
        "/project-profile-settings.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/project-profile-settings.css"))),
        "/providers.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/providers.css"))),
        "/preparation-timeout-admin.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/preparation-timeout-admin.css"))),
        "/context-help.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/context-help.css"))),
        "/i18n-en.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/i18n-en.js"))),
        "/i18n.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/i18n.js"))),
        "/swarm-shell.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/swarm-shell.js"))),
        "/task-detail-files.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/task-detail-files.js"))),
        "/lib/monaco/LICENSE.txt" => Some(("text/plain; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/LICENSE.txt"))),
        "/lib/monaco/ThirdPartyNotices.txt" => Some(("text/plain; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/ThirdPartyNotices.txt"))),
        "/lib/monaco/chunk-6NYP3BCE.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/chunk-6NYP3BCE.js"))),
        "/lib/monaco/chunk-LB5NC5KB.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/chunk-LB5NC5KB.js"))),
        "/lib/monaco/chunk-RFRKVIMS.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/chunk-RFRKVIMS.js"))),
        "/lib/monaco/chunk-SYF7BLLQ.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/chunk-SYF7BLLQ.js"))),
        "/lib/monaco/codicon-KP4OV2OO.ttf" => Some(("font/ttf", include_bytes!("../../../../../web/lib/monaco/codicon-KP4OV2OO.ttf"))),
        "/lib/monaco/editor.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/editor.css"))),
        "/lib/monaco/editor.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/editor.js"))),
        "/lib/monaco/json-worker.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/json-worker.js"))),
        "/lib/monaco/jsonMode-FCANVPFQ.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/jsonMode-FCANVPFQ.js"))),
        "/lib/monaco/jsonMode-K4MMNWJG.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/jsonMode-K4MMNWJG.css"))),
        "/lib/monaco/markdown-MIPYNTKF.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/markdown-MIPYNTKF.js"))),
        "/lib/monaco/worker.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/monaco/worker.js"))),
        "/swarm-workbench.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/swarm-workbench.js"))),
        "/swarm-workbench.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/swarm-workbench.css"))),
        "/trust-workbench.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/trust-workbench.js"))),
        "/workbench-shell.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/workbench-shell.js"))),
        "/cockpit-native-read.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-read.js"))),
        "/cockpit-native-instructions.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-instructions.js"))),
        "/cockpit-native-panels.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-panels.js"))),
        "/lib/dagre.min.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/lib/dagre.min.js"))),
        "/graph.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/graph.js"))),
        "/cockpit-native-graph.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-graph.js"))),
        "/cockpit-native-budget.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-budget.js"))),
        "/cockpit-native-logs.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-logs.js"))),
        "/cockpit-native-resume.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-resume.js"))),
        "/cockpit-native-observer-kit.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-observer-kit.js"))),
        "/cockpit-native-observer-learning.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-observer-learning.js"))),
        "/cockpit-native-observer.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-observer.js"))),
        "/cockpit-native-swl.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-swl.js"))),
        "/cockpit-swl.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/cockpit-swl.css"))),
        "/cockpit-observer.css" => Some(("text/css; charset=utf-8", include_bytes!("../../../../../web/cockpit-observer.css"))),
        "/runtime-health.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/runtime-health.js"))),
        "/cockpit-native-version.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-version.js"))),
        "/pricing.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/pricing.js"))),
        "/cockpit-native-pricing.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-pricing.js"))),
        "/cockpit-native-quotas.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native-quotas.js"))),
        "/cockpit-native.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-native.js"))),
        "/cockpit-authority.js" => Some(("application/javascript; charset=utf-8", include_bytes!("../../../../../web/cockpit-authority.js"))),
        "/native-runtime/base.css" => Some((
            "text/css; charset=utf-8",
            include_bytes!("../../../../../web/processes.css"),
        )),
        "/native-runtime/admin.css" => Some((
            "text/css; charset=utf-8",
            include_bytes!("../../../../../frontend/engine-settings/admin.css"),
        )),
        "/native-runtime/app.css" => Some((
            "text/css; charset=utf-8",
            include_bytes!("../../../../../web/native-runtime.css"),
        )),
        "/native-runtime/english.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../../../web/i18n-en.js"),
        )),
        "/native-runtime/i18n.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../../../web/i18n.js"),
        )),
        "/native-runtime/connection-probe.js" => Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-connection-probe.js"))),
        "/native-runtime/run-limits.js" => Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-run-limits.js"))),
        "/native-runtime/policy-receipt.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-policy-receipt.js"))),
        "/native-runtime/web-requests.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/web-requests.js"))),
        "/native-runtime/recorded-cursor.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/recorded-cursor.js"))),
        "/native-runtime/lifecycle-inventory.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-lifecycle-inventory.js"))),
        "/native-runtime/session-visit.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-session-visit.js"))),
        "/native-runtime/runtime-health.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-runtime-health.js"))),
        "/native-runtime/log-read-policy.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-log-read-policy.js"))),
        "/native-runtime/activity-policy.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-activity-policy.js"))),
        "/native-runtime/graph-performance.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-graph-performance.js"))),
        "/native-runtime/authority-admin.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-authority-admin.js"))),
        "/native-runtime/late-decision.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-late-decision.js"))),
        "/native-runtime/web-requests-admin.js"=>Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-web-requests.js"))),
        "/native-runtime/provider-wait.js" => Some(("application/javascript; charset=utf-8",include_bytes!("../../../../../web/native-provider-wait.js"))),
        "/native-runtime/settings.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../../../frontend/engine-settings/admin.js"),
        )),
        "/native-runtime/quotas.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../../../web/native-quotas.js"),
        )),
        "/native-runtime/cockpit.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../../../web/native-cockpit.js"),
        )),
        "/native-runtime/app.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../../../../../web/native-runtime.js"),
        )),
        _ => None,
    }
}
/// Render only trusted language/theme choices into one known static tag. No query
/// value becomes HTML. A source-contract mismatch is a server error, not partial UI.
fn page(r: &Request<Vec<u8>>) -> Result<Vec<u8>, HttpServiceError> {
    let template = include_str!("../../../../../web/native-runtime.html");
    let tag = "<html lang=\"fr\" data-theme=\"sombre\">";
    if template.matches(tag).count() != 1 {
        return Err(HttpServiceError::Refused("web-native-template-invalid"));
    }
    let query: Vec<_> = form_urlencoded::parse(r.uri().query().unwrap_or("").as_bytes()).collect();
    let language = if query.iter().any(|(k, v)| k == "lang" && v == "en") {
        "en"
    } else {
        "fr"
    };
    let theme = if query.iter().any(|(k, v)| k == "theme" && v == "etat") {
        "etat"
    } else {
        "sombre"
    };
    Ok(template
        .replacen(
            tag,
            &format!("<html lang=\"{language}\" data-theme=\"{theme}\">"),
            1,
        )
        .into_bytes())
}
/// Reopen the canonical product HTML, retaining its existing structure/styles.
/// Legacy scripts require the full Go snapshot and mutation contracts; select
/// explicit native adapters and the adopted workbench/lanes presentation instead,
/// never feed them fabricated snapshots. Security and audit links reuse the
/// authenticated Trust UI; their query selects presentation, not authority.
/// Only trusted source tags are parsed. Missing/unterminated tags refuse the
/// entire page; no filesystem lookup, user HTML or command is involved.
/// Theme defaults to dark (`sombre`); `?theme=etat` selects light.
fn cockpit_page(r: &Request<Vec<u8>>) -> Result<Vec<u8>, HttpServiceError> {
    let mut source = include_str!("../../../../../web/index.html").to_owned();
    while let Some(start) = source.find("<script") {
        let end = source[start..].find("</script>")
            .ok_or(HttpServiceError::Refused("web-cockpit-template-invalid"))?;
        source.replace_range(start..start + end + "</script>".len(), "");
    }
    if source.matches("</head>").count() != 1 {
        return Err(HttpServiceError::Refused("web-cockpit-template-invalid"));
    }
    source=source.replacen("<div class=\"nav-items\"><button data-view=\"logs\">", "<div class=\"nav-items\"><a href=\"/trust-actions.html?view=audit\" data-i18n>Audit et preuves</a><button data-view=\"logs\">",1);
    source=source.replacen("<button data-view=\"admin\">Administration</button>","<button data-view=\"admin\">Administration</button><a href=\"/trust-actions.html?view=security\" data-i18n>Sécurité</a>",1);
    // Wattson-style "Utilisateurs et accès" view next to Administration
    // (accounts, permissions, access logs from the authority daemon; the
    // entry hides itself outside authority mode).
    source=source.replacen("<button data-view=\"brainstorm\">Préparer avec l’IA</button>","<a href=\"/prepare.html\" data-i18n>Préparer avec l’IA</a>",1);
    let admin_button = "<button data-view=\"admin\">Administration</button>";
    let admin_section = "<section id=\"admin\" class=\"view\"";
    if source.matches(admin_button).count() != 1 || source.matches(admin_section).count() != 1 {
        return Err(HttpServiceError::Refused("web-cockpit-template-invalid"));
    }
    source = source.replacen(admin_button, "<button data-view=\"admin\">Administration</button><button data-view=\"authority\">Utilisateurs et accès</button>", 1);
    source = source.replacen(admin_section, "<section id=\"authority\" class=\"view\" hidden aria-labelledby=\"authority-title\"><h2 id=\"authority-title\">Utilisateurs et accès</h2><div id=\"native-authority-admin\" hidden></div></section><section id=\"admin\" class=\"view\"", 1);
    let scripts = "<meta name=\"swarm-style-nonce\" content=\"\"><link rel=\"stylesheet\" href=\"/native-runtime/admin.css\"><link rel=\"stylesheet\" href=\"/swarm-workbench.css\"><script src=\"/i18n-en.js\" defer></script><script src=\"/i18n.js\" defer></script><script src=\"/swarm-shell.js\" defer></script><script src=\"/lib/dagre.min.js\" defer></script><script src=\"/graph.js\" defer></script><script src=\"/cockpit-native-graph.js\" defer></script><script src=\"/task-detail-files.js\" defer></script><script src=\"/swarm-workbench.js\" defer></script><script src=\"/cockpit-native-read.js\" defer></script><script src=\"/cockpit-native-panels.js\" defer></script><script src=\"/cockpit-native-budget.js\" defer></script><script src=\"/native-runtime/quotas.js\" defer></script><script src=\"/cockpit-native-quotas.js\" defer></script><script src=\"/cockpit-native-pricing.js\" defer></script><script src=\"/pricing.js\" defer></script><script src=\"/cockpit-native-version.js\" defer></script><script src=\"/runtime-health.js\" defer></script><script src=\"/cockpit-native-resume.js\" defer></script><link rel=\"stylesheet\" href=\"/cockpit-observer.css\"><script src=\"/cockpit-native-observer-kit.js\" defer></script><script src=\"/cockpit-native-observer-learning.js\" defer></script><script src=\"/cockpit-native-observer.js\" defer></script><link rel=\"stylesheet\" href=\"/cockpit-swl.css\"><script src=\"/cockpit-native-swl.js\" defer></script><script src=\"/cockpit-native-logs.js\" defer></script><script src=\"/cockpit-native-instructions.js\" defer></script><script src=\"/native-runtime/authority-admin.js\" defer></script><script src=\"/cockpit-authority.js\" defer></script><script src=\"/cockpit-native.js\" defer></script></head>";
    source = source.replacen("</head>", scripts, 1);
    let tag = "<html lang=\"fr\" data-theme=\"etat\">";
    if source.matches(tag).count() != 1 {
        return Err(HttpServiceError::Refused("web-cockpit-template-invalid"));
    }
    let query: Vec<_> = form_urlencoded::parse(r.uri().query().unwrap_or("").as_bytes()).collect();
    let language = if query.iter().any(|(k,v)| k=="lang" && v=="en") { "en" } else { "fr" };
    // Dark is the default, like /prepare.html and /native-runtime.html; only an
    // explicit `theme=etat` selects the light theme.
    let theme = if query.iter().any(|(k,v)| k=="theme" && v=="etat") { "etat" } else { "sombre" };
    Ok(source.replacen(tag, &format!("<html lang=\"{language}\" data-theme=\"{theme}\">"), 1).into_bytes())
}

/// Respond only after the caller checks the scoped cookie/exact Host and CSRF for
/// non-GET/HEAD methods. Assets cannot mutate Root; unsupported methods return405.
/// Shared CSP/no-store/HEAD behavior applies. The page hosts native reads and
/// explicitly ported task/settings/instruction edits, not complete parity.
/// Explicit writes reuse protected Root APIs and their revision/ownership checks;
/// asset delivery itself grants no mutation or complete workflow authority.
pub(super) fn reply(r: &Request<Vec<u8>>) -> Result<HttpReply, HttpServiceError> {
    if !matches!(*r.method(), Method::GET | Method::HEAD) {
        return Err(HttpServiceError::Method("GET, HEAD"));
    }
    let (kind, bytes) = if r.uri().path() == "/" {
        ("text/html; charset=utf-8", cockpit_page(r)?)
    } else if r.uri().path() == "/prepare.html" {
        ("text/html; charset=utf-8", super::native_preparation::page(r)?)
    } else if r.uri().path() == "/native-runtime.html" {
        ("text/html; charset=utf-8", page(r)?)
    } else {
        let (kind, bytes) =
            asset(r.uri().path()).ok_or(HttpServiceError::Refused("web-route-unported"))?;
        (kind, bytes.to_vec())
    };
    let (bytes, nonce) = if r.uri().path() == "/" {
        super::live::harness_page(&bytes)?
    } else {
        (bytes, None)
    };
    let mut response = response(StatusCode::OK, bytes, r.method() == Method::HEAD, None);
    if let Some(nonce) = nonce {
        super::live::apply_style_nonce(&mut response, &nonce, true)?;
    }
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    Ok(HttpReply {
        response,
        failure: None,
        recorded_work: None,
        configuration_may_be_recorded: false,
        recorded_configuration: None,
    })
}
