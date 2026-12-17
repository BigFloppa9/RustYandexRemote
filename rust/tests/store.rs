use rusqlite::{params, Connection};
use stationbot_luna::store::{Role, Store, StoreError};

#[test]
fn respects_existing_roles_and_recovers_unfinished_actions() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    {
        let store = Store::open(&path, 1).unwrap();
        assert!(store
            .begin_action("req1", 1, "station", "volume", 10.0)
            .unwrap());
        assert!(!store
            .begin_action("req1", 1, "station", "volume", 10.0)
            .unwrap());
    }
    let db = Connection::open(&path).unwrap();
    db.execute("INSERT INTO members VALUES (?,?)", params![2, "operator"])
        .unwrap();
    db.execute(
        "INSERT INTO timers VALUES (?,?,?,?,?,?)",
        params!["x", 2, 2, "station", 20.0, "dispatching"],
    )
    .unwrap();
    db.execute(
        "INSERT INTO timers VALUES (?,?,?,?,?,?)",
        params!["y", 2, 2, "station", 30.0, "pending"],
    )
    .unwrap();
    drop(db);
    let mut store = Store::open(&path, 1).unwrap();
    assert_eq!(store.role(1).unwrap(), Some(Role::Owner));
    assert_eq!(store.role(2).unwrap(), Some(Role::Operator));
    assert!(matches!(
        store.require(2, Role::Owner),
        Err(StoreError::Forbidden)
    ));
    assert!(matches!(store.revoke(2, 1), Err(StoreError::Forbidden)));
    store.revoke(1, 2).unwrap();
    assert_eq!(store.role(2).unwrap(), None);
    drop(store);
    let db = Connection::open(&path).unwrap();
    let action: String = db
        .query_row(
            "SELECT status FROM actions WHERE request_id='req1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let first: String = db
        .query_row("SELECT status FROM timers WHERE id='x'", [], |r| r.get(0))
        .unwrap();
    let second: String = db
        .query_row("SELECT status FROM timers WHERE id='y'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        (action.as_str(), first.as_str(), second.as_str()),
        ("unknown", "unknown", "cancelled")
    );
}

#[test]
fn refuses_newer_schema_without_downgrade() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("future.db");
    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "user_version", 42).unwrap();
    drop(db);
    assert!(matches!(Store::open(&path, 1), Err(StoreError::Version)));
    let db = Connection::open(&path).unwrap();
    let version: u32 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 42);
}

#[test]
fn username_invitation_requires_live_claim_and_owner_approval() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("state.db"), 1).unwrap();
    assert!(matches!(
        store.invite(2, "@friend", Role::Operator, 100.0),
        Err(StoreError::Forbidden)
    ));
    assert!(matches!(
        store.invite(1, "@friend", Role::Owner, 100.0),
        Err(StoreError::Invalid)
    ));
    store.invite(1, "@Friend", Role::Operator, 100.0).unwrap();
    assert!(store.claim(2, "FRIEND", 200.0).unwrap());
    assert_eq!(store.role(2).unwrap(), None);
    assert!(matches!(
        store.approve(1, 2, 86500.0),
        Err(StoreError::Invalid)
    ));
    store.approve(1, 2, 300.0).unwrap();
    assert_eq!(store.role(2).unwrap(), Some(Role::Operator));
    assert!(!store.claim(3, "friend", 301.0).unwrap());
}

#[test]
fn timers_are_dispatched_once_and_recovered_as_unknown_after_restart() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    let mut store = Store::open(&path, 1).unwrap();
    let id = store.timer(1, 1, "station", 5, 100.0).unwrap();
    assert!(store.due_timers(104.0).unwrap().is_empty());
    assert_eq!(store.due_timers(105.0).unwrap()[0].id, id);
    assert!(store.due_timers(200.0).unwrap().is_empty());
    drop(store);
    let mut store = Store::open(&path, 1).unwrap();
    assert!(store.due_timers(300.0).unwrap().is_empty());
    drop(store);
    let db = Connection::open(&path).unwrap();
    let status: String = db
        .query_row("SELECT status FROM timers WHERE id=?", [id], |r| r.get(0))
        .unwrap();
    assert_eq!(status, "unknown");
}

#[test]
fn opens_python_generated_fixture_and_preserves_identity_and_selection() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("copy.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/python_v1.sql")).unwrap();
    drop(db);
    let store = Store::open(&path, 123456).unwrap();
    assert_eq!(store.role(200001).unwrap(), Some(Role::Operator));
    assert_eq!(store.selected(200001, "default").unwrap(), "living_room");
    assert!(!store
        .begin_action("synthetic:1", 200001, "living_room", "volume", 42.0)
        .unwrap());
    drop(store);
    let db = Connection::open(&path).unwrap();
    let status: String = db
        .query_row(
            "SELECT status FROM actions WHERE request_id='synthetic:1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let timers: u32 = db
        .query_row(
            "SELECT count(*) FROM timers WHERE status='pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "unknown");
    assert_eq!(timers, 1);
}
