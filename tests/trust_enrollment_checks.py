"""Verify the frozen enrollment cases against complete, per-target libtest output.

Use explicit reviewed names. Never infer expected coverage from the source under
test or from a count. The filtered engine library omits unrelated modules.
"""
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# This inventory is the recipe contract. Review changes alongside Rust tests.
CASES = {
    "governance": [
        "governance_policy_persists_and_preview_is_read_only",
        "governance_public_signatures_checkpoints_and_revocation",
        "governance_invalid_policy_refuses_and_omission_preserves",
        "governance_audit_links_pending_and_completed_transaction",
        "governance_effect_conflicts_preserve_business_state",
        "governance_review_alias_cannot_bypass_separation",
        "governance_review_revocation_preserves_historical_audit",
        "governance_reconcile_survives_later_group_conflict",
        "governance_review_new_missing_target_is_recorded",
        "governance_review_new_foreign_root_revoke_is_independent",
        "governance_enrollment_mapping_has_no_local_token_fallback"
    ],
    "engine": [
        "enrolled_configuration_uses_egress_control_before_sql",
        "enrolled_biba_action_current_source_exact_root_bytes_plan_and_replay",
        "enrolled_biba_rechecks_revision_and_disabled_mapping",
        "enrolled_approver_cannot_bypass_exact_financial_validation"
    ],
    "authority": [
        "authenticated_startup_pinned_real_sources_execute_once_and_reopen",
        "authenticated_startup_wrong_pin_and_personal_domain_refuse_then_recover_without_configuration",
        "authenticated_startup_partial_business_open_failure_releases_personal_owner_for_recovery",
        "personal_lifecycle_cold_enrollment_exactly_once_and_reopen_execute",
        "personal_lifecycle_private_key_refusal_precedes_source_locks_and_recovers",
        "personal_lifecycle_cancellation_refuses_without_initializing_and_fresh_context_recovers",
        "personal_lifecycle_stale_initial_head_never_adopts_current_journal",
        "authenticated_trust_action_uses_current_principal_and_exact_grant",
        "authenticated_trust_action_retains_outcome_after_cancellation",
        "authenticated_trust_action_holds_and_rechecks_revocation"
    ],
    "web": [
        "enrolled_http_exact_intent_current_identity_and_no_fallback",
        "enrolled_http_preview_holds_plan_without_readonly_transaction_failure",
        "enrolled_server_foreign_root_refuses_before_session_publication"
    ],
    "call": [
        "root_store::trust_enrollment_call::tests::refusal_classification_never_hides_late_effect",
        "root_store::trust_enrollment_call::tests::late_authority_failure_retains_reply_and_publication",
        "root_store::trust_enrollment_call::tests::personal_after_use_retains_action_and_both_authority_causes",
        "root_store::trust_enrollment_call::tests::independent_action_cause_and_missing_result_are_not_success"
    ],
    "cli": [
        "enrollment_call_provisions_exact_permission_and_refuses_bad_pin",
        "enrollment_server_binds_owned_source_and_drains"
    ]
}

TARGETS = {
    'governance': ('swarm-engine', '--test', 'trust_governance'),
    'engine': ('swarm-engine', '--test', 'trust_enrollment'),
    'authority': ('swarm-enrollment-authority', '--test', 'authenticated_startup'),
    'web': ('swarm-web', '--test', 'trust_enrollment'),
    'call': ('swarm-engine', '--lib', 'root_store::trust_enrollment_call::tests'),
    'cli': ('swarm-cli', '--test', 'trust_enrollment'),
    'capability': ('swarm-enrollment-authority', '--doc', 'trust_action'),
}


def command(key):
    """Build a locked, offline command through the admitted external Cargo launcher."""
    package, kind, selector = TARGETS[key]
    return [sys.executable, '-B', 'tools/verification/build_storage.py', 'external-run',
            'test', '--manifest-path', 'rust/Cargo.toml', '--offline', '--locked',
            '-p', package, kind, selector, '--', '--format', 'pretty']


def verify(key, code, output):
    """Return exact passed names or refuse incomplete, repeated or unexpected output.

    Input is stdout from one target. Only the explicitly filtered library and doctest
    may have unrelated filtered tests. Test output is captured by libtest.
    """
    if key == 'capability':
        # The source line and crate-relative prefix vary with rustdoc.
        output, count = re.subn(
            r'^test (?:crates/swarm-enrollment-authority/)?src/control/trust_action\.rs'
            r' - (?:control::)?trust_action::Identity \(line [0-9]+\) - compile fail \.\.\. ok$',
            'test trust_action::Identity ... ok', output, flags=re.M)
        if count != 1:
            raise ValueError('expected one original Identity compile-fail doctest')
        expected = ['trust_action::Identity']
    else:
        expected = CASES[key]
    names = re.findall(r'^test (\S+) \.\.\. ok$', output, re.M)
    summaries = [line for line in output.splitlines() if line.startswith('test result:')]
    summary = re.fullmatch(
        r'test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; '
        r'(\d+) filtered out; finished in .+', summaries[0]) if len(summaries) == 1 else None
    if (code or not expected or len(set(expected)) != len(expected)
            or Counter(names) != Counter(expected) or not summary
            or int(summary[1]) != len(expected) or (key not in ('call', 'capability') and int(summary[2]))
            or len(re.findall(r'^test (?!result:)', output, re.M)) != len(expected)):
        raise ValueError(f'{key}: exit={code}, missing={Counter(expected)-Counter(names)}, '
                         f'extra={Counter(names)-Counter(expected)}, summaries={summaries}')
    return names


def main():
    """Run one named target, forward its transcript and emit a marker only after verification."""
    key, = sys.argv[1:]
    result = subprocess.run(command(key), cwd=ROOT, stdout=subprocess.PIPE)
    sys.stdout.buffer.write(result.stdout)
    sys.stdout.buffer.flush()
    names = verify(key, result.returncode, result.stdout.decode())
    print('ENROLLMENT_VERIFIED', key, len(names))


if __name__ == '__main__':
    main()
