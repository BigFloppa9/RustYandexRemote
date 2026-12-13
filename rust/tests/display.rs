use stationbot_luna::{display::segment_frame, Error};

#[test]
fn frame_uses_advertised_numbering_and_rejects_missing_topology() {
    let segments: Vec<String> = (1..=4)
        .flat_map(|i| "ABCDEFG".chars().map(move |p| format!("{p}{i}")))
        .collect();
    let frame = segment_frame("1", 50, &segments).unwrap();
    assert_eq!(frame.len(), 2);
    assert_eq!(frame["B4"], 50);
    assert_eq!(frame["C4"], 50);
    assert!(matches!(
        segment_frame("1", 50, &segments[..20]),
        Err(Error::Capability)
    ));
    assert!(matches!(
        segment_frame("!", 50, &segments),
        Err(Error::Input)
    ));
}
