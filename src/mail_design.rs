//! HTML is generated from plain text only. No template variable can introduce markup.
use serde_json::Value;
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub fn destination(kind: &str, vars: &Value, origin: &str) -> String {
    let path = match kind {
        "verification" | "email_login" => "/login".to_owned(),
        "telegram_unlink" => "/app/security".to_owned(),
        "password_reset" => "/forgot-password".to_owned(),
        "auto_renew_success" | "auto_renew_attention" => "/app/security".to_owned(),
        "metered_low" => "/app/wallet".to_owned(),
        "expiry" | "traffic" => "/app/subscription".to_owned(),
        "ticket_reply" => format!(
            "/app/tickets?ticket={}",
            vars["ticket_id"]
                .as_str()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0)
        ),
        _ => "/app".to_owned(),
    };
    format!("{}{}", origin.trim_end_matches('/'), path)
}
pub fn html(
    site: &str,
    subject: &str,
    body: &str,
    kind: &str,
    vars: &Value,
    origin: &str,
) -> String {
    let (label, action) = match kind {
        "verification" => ("验证您的邮箱", "返回站点"),
        "email_login" => ("邮箱验证码登录", "前往登录"),
        "password_reset" => ("找回账户密码", "重置密码"),
        "auto_renew_success" => ("自动续费成功", "查看续费设置"),
        "auto_renew_attention" => ("自动续费提醒", "处理续费"),
        "expiry" => ("套餐到期提醒", "查看我的订阅"),
        "metered_low" => ("按量套餐余额提醒", "前往充值"),
        "traffic" => ("流量使用提醒", "查看我的订阅"),
        "login" => ("账户安全", "查看账户"),
        "ticket_reply" => ("工单新回复", "查看工单"),
        _ => ("站点通知", "前往站点"),
    };
    let url = escape(&destination(kind, vars, origin));
    let content = body.split('\n').map(|line| {
        if matches!(kind, "verification" | "password_reset" | "email_login" | "telegram_unlink") && !line.trim().is_empty() && Some(line.trim()) == vars["code"].as_str() {
            format!("<div style=\"margin:12px 0;padding:20px;background:#eff6ff;border:1px solid #dbeafe;border-radius:12px;font-size:30px;font-weight:700;letter-spacing:8px;color:#1d4ed8;text-align:center\">{}</div>", escape(line.trim()))
        } else {format!("{}<br>", escape(line))}
    }).collect::<String>();
    let site = escape(site);
    let subject = escape(subject);
    format!(
        r#"<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{subject}</title></head>
<body style="margin:0;padding:0;background:#f3f6fb;color:#243247;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI','Microsoft YaHei',sans-serif">
<div style="display:none;max-height:0;overflow:hidden;mso-hide:all">{subject}</div>
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" style="background:#f3f6fb"><tr><td align="center" style="padding:32px 16px">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" style="max-width:600px;table-layout:fixed">
<tr><td style="padding:0 8px 20px;font-size:20px;font-weight:700;color:#1e40af;word-break:break-word">{site}</td></tr>
<tr><td style="background:#ffffff;border:1px solid #e2e8f0;border-top:4px solid #3b82f6;border-radius:16px;padding:32px 24px;word-break:break-word;overflow-wrap:anywhere">
<div style="font-size:12px;font-weight:600;letter-spacing:1px;color:#2563eb;margin-bottom:12px">{label}</div>
<h1 style="margin:0 0 24px;font-size:22px;line-height:1.5;color:#172b4d">{subject}</h1>
<div style="font-size:15px;line-height:1.9;color:#475569">{content}</div>
<table role="presentation" cellspacing="0" cellpadding="0" style="margin-top:28px"><tr><td style="background:#2563eb;border-radius:8px"><a href="{url}" style="display:inline-block;padding:13px 24px;color:#ffffff;text-decoration:none;font-size:14px;font-weight:600">{action} &rarr;</a></td></tr></table>
<div style="margin-top:28px;padding-top:20px;border-top:1px solid #edf2f7;font-size:12px;line-height:1.8;color:#64748b">按钮无法打开？请复制下方地址到浏览器：<br><a href="{url}" style="color:#2563eb;word-break:break-all">{url}</a></div>
</td></tr><tr><td style="padding:22px 12px;text-align:center;font-size:12px;line-height:1.9;color:#64748b">{site}<br>这是一封系统邮件，请通过站点工单联系我们。</td></tr>
</table></td></tr></table></body></html>"#
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn escapes_content_and_restricts_ticket_url() {
        let h = html(
            "<site>",
            "<subject>",
            "<script>alert(1)</script>\nhello & goodbye",
            "ticket_reply",
            &json!({"ticket_id":"\" onclick=evil"}),
            "https://panel.example",
        );
        assert!(!h.contains("<script>"));
        assert!(h.contains("&lt;script&gt;"));
        assert!(h.contains("hello &amp; goodbye"));
        assert!(h.contains("/app/tickets?ticket=0"));
    }
    #[test]
    fn verification_code_is_readable_and_plaintext_remains_separate() {
        let h = html(
            "Panel",
            "Verification",
            "Code:\n123456\nNever share",
            "verification",
            &json!({"code":"123456"}),
            "https://panel.example",
        );
        assert!(h.contains("letter-spacing:8px"));
        assert!(h.contains(">123456</div>"));
        assert!(h.contains("Never share"));
    }
}
