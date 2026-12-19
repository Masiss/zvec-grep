use code_unified::{Profile, UnifiedResult, analyze};

const SAMPLE: &str = r#"
export interface Service { call(input: string): number; }
export class Client implements Service {
  count = 0;
  call(input: string): number { return this.count + input.length; }
}
export function run(client: Client) { return client.call("x"); }
"#;

#[test]
fn outline_profile_preserves_rich_outline_contract() {
    let result = analyze(SAMPLE, Profile::Outline);
    let UnifiedResult::Outline(parsed) = result else {
        panic!("outline result")
    };
    let expected = code_frontend::parse_js_outline(SAMPLE);
    assert_eq!(parsed, expected);
    assert!(
        parsed
            .declarations
            .iter()
            .any(|d| d.name.text(SAMPLE) == Some("Service"))
    );
    assert!(
        parsed
            .declarations
            .iter()
            .any(|d| d.name.text(SAMPLE) == Some("Client"))
    );
    assert!(
        parsed
            .declarations
            .iter()
            .any(|d| d.name.text(SAMPLE) == Some("run"))
    );
}

#[test]
fn deep_profiles_match_fact_engine_contracts() {
    for (profile, facts_profile) in [
        (Profile::References, code_facts::Profile::References),
        (Profile::Operations, code_facts::Profile::Operations),
        (Profile::ControlFlow, code_facts::Profile::ControlFlow),
        (Profile::Full, code_facts::Profile::Full),
    ] {
        let options = code_facts::AnalysisOptions {
            profile: facts_profile,
            representation: code_facts::Representation::Direct,
        };
        let expected = code_facts::analyze(SAMPLE, options);
        let result = analyze(SAMPLE, profile);
        let UnifiedResult::Facts(facts) = result else {
            panic!("facts result")
        };
        assert_eq!(facts, expected);
    }
}

#[test]
fn profile_lowering_is_selective() {
    assert_eq!(Profile::Outline.lower(), None);
    assert_eq!(
        Profile::References.lower(),
        Some(code_facts::Profile::References)
    );
    assert_eq!(
        Profile::Operations.lower(),
        Some(code_facts::Profile::Operations)
    );
    assert_eq!(
        Profile::ControlFlow.lower(),
        Some(code_facts::Profile::ControlFlow)
    );
    assert_eq!(Profile::Full.lower(), Some(code_facts::Profile::Full));
}
