//! Opt-in check against a COPY of a production state directory (never the live one).
//! STATIONBOT_STATE_COPY=/path/to/copy STATIONBOT_OWNER_ID=123 cargo test --test state_copy -- --ignored
use stationbot_luna::{
    assets::Assets,
    store::{Role, Store},
};
use std::path::PathBuf;

#[test]
#[ignore]
fn production_state_copy_opens_with_roles_history_and_assets_intact() {
    let dir = PathBuf::from(std::env::var("STATIONBOT_STATE_COPY").expect("STATIONBOT_STATE_COPY"));
    let owner: i64 = std::env::var("STATIONBOT_OWNER_ID")
        .expect("STATIONBOT_OWNER_ID")
        .parse()
        .unwrap();
    let store = Store::open(&dir.join("stationbot.db"), owner).unwrap();
    assert_eq!(store.role(owner).unwrap(), Some(Role::Owner));
    let members = store.members().unwrap();
    let history = store.history(owner).unwrap();
    let dialogs_ok = store.dialogs("station2").is_ok() && store.dialogs("mini3pro").is_ok();
    let suggestions = store.suggestions().unwrap();
    assert!(dialogs_ok);
    let assets = Assets::new(&dir).unwrap();
    let inventory = assets.inventory(None).unwrap();
    println!(
        "members={} history={} suggestions={} assets={}",
        members.len(),
        history.len(),
        suggestions.len(),
        inventory.len()
    );
    // Opening twice must be idempotent and keep every row.
    drop(store);
    let again = Store::open(&dir.join("stationbot.db"), owner).unwrap();
    assert_eq!(again.members().unwrap().len(), members.len());
    assert!(assets.backup().unwrap().len() > 22);
}
