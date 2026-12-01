use serde_json::json;
use astriva_protocol::nodes;
#[test]
fn retained_hidden_settings_do_not_break_mask_changes() {
    assert!(nodes::validate("vless",&json!({"transport":"mkcp","kcp_mask":"salamander","kcp_header":"dns","kcp_secret":"some!secret"}),"uploaded").is_ok());
    assert!(nodes::validate("vless",&json!({"transport":"mkcp","kcp_mask":"mkcp-legacy","kcp_header":"dns","kcp_secret":"some!secret"}),"uploaded").is_err());
}
#[test]
fn xray_does_not_silently_ignore_singbox_only_settings() {
    assert!(
        nodes::validate(
            "vless",
            &json!({"transport":"xhttp","tls_handshake_timeout":20}),
            "uploaded"
        )
        .is_err()
    );
    assert!(
        nodes::validate(
            "vless",
            &json!({"transport":"xhttp","tls_min":"1.3","tls_max":"1.3"}),
            "uploaded"
        )
        .is_ok()
    );
}
