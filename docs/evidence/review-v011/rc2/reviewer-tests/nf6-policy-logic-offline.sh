# case <name> <env.json> <dbp.json> <ruleset json or "">
case_() { d=$(mktemp -d); echo "$2" > $d/env.json; echo "$3" > $d/dbp.json; [ -n "$4" ] && echo "$4" > $d/rs-1.json; (cd $d && python3 -I ~/.cache/santa-v011-review/nf6/policy.py >o 2>&1; echo "$1: exit $? $(tail -n1 o)"); rm -rf $d; }
cd "$(dirname "$0")"
ENV='{"protection_rules":[{"type":"required_reviewers","reviewers":[{"type":"User","reviewer":{"id":1}}]}],"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}'
DBP='{"total_count":1,"branch_policies":[{"id":1,"name":"v*","type":"tag"}]}'
RS='{"id":1,"name":"release tags","target":"tag","enforcement":"active","conditions":{"ref_name":{"include":["refs/tags/v*"],"exclude":[]}},"rules":[{"type":"creation"},{"type":"update"},{"type":"deletion"}],"bypass_actors":[{"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"always"}]}'
case_ "documented configuration (expect 0)" "$ENV" "$DBP" "$RS"
case_ "no reviewers (expect 1)" '{"protection_rules":[],"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}' "$DBP" "$RS"
case_ "protected-branches policy (expect 1)" '{"protection_rules":[{"type":"required_reviewers","reviewers":[{}]}],"deployment_branch_policy":{"protected_branches":true,"custom_branch_policies":false}}' "$DBP" "$RS"
case_ "extra branch policy (expect 1)" "$ENV" '{"branch_policies":[{"name":"v*","type":"tag"},{"name":"main","type":"branch"}]}' "$RS"
case_ "ruleset evaluate-only (expect 1)" "$ENV" "$DBP" "$(echo "$RS" | sed 's/"active"/"evaluate"/')"
case_ "ruleset other pattern (expect 1)" "$ENV" "$DBP" "$(echo "$RS" | sed 's|refs/tags/v\*|refs/tags/foo|')"
case_ "ruleset without deletion rule (expect 1)" "$ENV" "$DBP" "$(echo "$RS" | sed 's/,{"type":"deletion"}//')"
case_ "ruleset with write-role bypass (expect 1)" "$ENV" "$DBP" "$(echo "$RS" | sed 's/"actor_id":5/"actor_id":4/')"
case_ "no ruleset (expect 1)" "$ENV" "$DBP" ""
