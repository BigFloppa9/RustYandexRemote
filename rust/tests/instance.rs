use stationbot_luna::instance::InstanceLock;

#[test]
fn second_process_lock_is_rejected_and_released_on_drop() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("instance.lock");
    let first = InstanceLock::acquire(&path).unwrap();
    assert!(InstanceLock::acquire(&path).is_err());
    drop(first);
    assert!(InstanceLock::acquire(&path).is_ok());
}

#[cfg(unix)]
#[test]
fn python_flock_and_rust_lock_exclude_each_other() {
    use std::{
        io::BufRead,
        process::{Command, Stdio},
    };
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("instance.lock");
    let mut python = Command::new("python3")
        .args(["-u", "-c", "import fcntl,sys; f=open(sys.argv[1],'a+b'); fcntl.flock(f,fcntl.LOCK_EX); print('ready',flush=True); sys.stdin.read()"])
        .arg(&path).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    std::io::BufReader::new(python.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), "ready");
    assert!(InstanceLock::acquire(&path).is_err());
    drop(python.stdin.take());
    assert!(python.wait().unwrap().success());
    assert!(InstanceLock::acquire(&path).is_ok());
}
