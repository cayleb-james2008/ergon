//! Two-step sign-in: once someone turns it on, a password alone no longer gets in, a code works
//! once, and an administrator can switch it off for someone who lost their phone.

use ergon_rs::auth::AuthStore;
use ergon_rs::two_step::{code_at, unbase32};
use ergon_rs::{records, Config, PeopleState};
use std::sync::RwLock;

#[test]
fn a_password_alone_stops_working_once_two_step_is_on_and_a_lost_phone_can_be_reset() {
    let root = std::env::temp_dir().join(format!("ergon-two-step-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let people = RwLock::new(PeopleState::load(&cfg));
    let auth = AuthStore::load(&cfg.data_dir);
    let ada = auth.setup_initial_admin("ada", "AdminPassword123", Some("Ada"), Some("ada@x.example"), &people, &cfg).unwrap();
    let dir = &cfg.data_dir;

    assert!(auth.login_local("ada", "AdminPassword123", "c1").is_ok(), "no second step yet");

    let setup = ergon_rs::two_step::begin(dir, &ada.id, "ada").unwrap();
    assert!(setup["otpauth"].as_str().unwrap().starts_with("otpauth://totp/Ergon:ada?secret="));
    let secret = unbase32(setup["secret"].as_str().unwrap()).unwrap();
    let step = records::now_millis() / 30_000;
    // Setup alone changes nothing, and a wrong first code does not turn it on.
    assert!(auth.login_local("ada", "AdminPassword123", "c1").is_ok());
    assert!(ergon_rs::two_step::confirm(dir, &ada.id, "000000").is_err() || code_at(&secret, step) == "000000");
    ergon_rs::two_step::confirm(dir, &ada.id, &code_at(&secret, step)).unwrap();
    assert!(ergon_rs::two_step::enabled(dir, &ada.id));

    // Password alone: refused, and told why. A wrong code: refused. The right next code: in.
    assert_eq!(auth.login_local("ada", "AdminPassword123", "c2").unwrap_err().1, "two-step code required");
    assert_eq!(auth.login_local_with_code("ada", "AdminPassword123", "123456", "c2").unwrap_err().0, 401);
    assert_eq!(auth.login_local_with_code("ada", "WrongPassword999", &code_at(&secret, step + 1), "c2").unwrap_err().1, "invalid username or password");
    let next = code_at(&secret, step + 1);
    assert!(auth.login_local_with_code("ada", "AdminPassword123", &next, "c2").is_ok());
    // A code works once.
    assert!(auth.login_local_with_code("ada", "AdminPassword123", &next, "c2").is_err());

    // Lost phone: the administrator resets it; the password signs in again, and setup can start over.
    ergon_rs::two_step::disable(dir, &ada.id, None).unwrap();
    assert!(auth.login_local("ada", "AdminPassword123", "c3").is_ok());
    assert!(ergon_rs::two_step::begin(dir, &ada.id, "ada").is_ok());
    // The file holding the secrets is private.
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(dir.join("auth_two_step.json")).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(&root);
}
