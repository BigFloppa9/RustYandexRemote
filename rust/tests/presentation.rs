use stationbot_luna::presentation::result_card;

#[test]
fn cards_match_python_reference_output() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/presentation_cases.json")).unwrap();
    assert!(cases.len() >= 40);
    let mut failures = Vec::new();
    for case in &cases {
        let action = case["action"].as_str().unwrap();
        let actual = result_card(
            action,
            &case["value"],
            case["station"].as_str(),
            case["timezone"].as_str().unwrap(),
        );
        if actual != case["expected"].as_str().unwrap() {
            failures.push(format!(
                "{action}: {:?}\n--- expected\n{}\n--- actual\n{actual}",
                case["value"],
                case["expected"].as_str().unwrap()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
