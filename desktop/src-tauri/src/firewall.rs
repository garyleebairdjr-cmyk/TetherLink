//! Finds this computer's firewall, opens the port with the user's consent, or writes the request
//! for an administrator. Linux is tested; the Windows and macOS parts are written from their
//! documentation and have not run on those systems yet.
use serde::Serialize;
use serde_json::Value;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// No firewall is on, so nothing blocks the phone.
    Off,
    Open,
    Closed,
    Unknown,
}
#[derive(Debug, PartialEq, Serialize)]
pub struct Report {
    pub product: String,
    pub state: State,
    /// Tether Link can make the change itself after the user confirms.
    pub can_fix: bool,
    pub detail: String,
    pub admin: String,
}

fn out(cmd: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new(cmd);
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    let o = c.output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}
fn exe() -> String {
    std::env::current_exe().map(|p| p.display().to_string().trim_end_matches(" (deleted)").to_string()).unwrap_or_else(|_| "Tether Link".into())
}

pub fn admin_text(os: &str, product: &str, port: u16, exe: &str) -> String {
    let how = match (os, product) {
        ("windows", _) => format!("\n\nPowerShell, as administrator:\n{}", win_rule(port, exe)),
        ("macos", _) => format!("\n\nTerminal:\n{}", mac_rule(exe)),
        (_, "ufw") => ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"].iter().fold("\n\nTerminal:".to_string(), |a, n| format!("{a}\nsudo ufw allow proto tcp from {n} to any port {port}")),
        (_, "firewalld") => format!("\n\nTerminal (or limit it to the local network with a rich rule):\nsudo firewall-cmd --permanent --add-port={port}/tcp\nsudo firewall-cmd --reload"),
        _ => String::new(),
    };
    format!(
        "Please allow Tether Link on this computer.\n\nProgram: {exe}\nFirewall: {product}\nChange: allow incoming TCP connections to port {port} from the local network only.\n\
         Optional: allow UDP port 5353 (mDNS), so the phone can find this computer when its address changes.\n\
         Why: the user's paired phone connects to this computer over the local network. Connections are encrypted (TLS 1.3) and only the paired phone is accepted. No internet access is needed.{how}"
    )
}

// ---- Windows ----
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}
fn win_rule(port: u16, exe: &str) -> String {
    format!(
        "Remove-NetFirewallRule -DisplayName 'Tether Link' -ErrorAction SilentlyContinue; New-NetFirewallRule -DisplayName 'Tether Link' -Direction Inbound -Action Allow -Protocol TCP -LocalPort {port} -Program {} -RemoteAddress LocalSubnet",
        ps_quote(exe)
    )
}
const WIN_PROBE: &str = "$p=(Get-NetConnectionProfile|Select -First 1).NetworkCategory; $n=if($p -eq 'DomainAuthenticated'){'Domain'}else{\"$p\"}; \
$f=Get-NetFirewallProfile -PolicyStore ActiveStore -Name $n; \
$r=Get-NetFirewallRule -DisplayName 'Tether Link' -ErrorAction SilentlyContinue|?{$_.Enabled -eq 'True' -and $_.Action -eq 'Allow'}; \
$o=Get-CimInstance -Namespace root/SecurityCenter2 -ClassName FirewallProduct -ErrorAction SilentlyContinue; \
@{enabled=\"$($f.Enabled)\";local=\"$($f.AllowLocalFirewallRules)\";ports=@($r|Get-NetFirewallPortFilter|%{\"$($_.LocalPort)\"});other=@($o|%{$_.displayName})}|ConvertTo-Json -Compress";

pub fn read_windows(json: &str, port: u16, exe: &str) -> Report {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let list = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>()).unwrap_or_default();
    let other = list("other");
    let product = if other.is_empty() { "Windows Firewall".to_string() } else { other.join(", ") };
    let (state, can_fix, detail) = if !other.is_empty() {
        (State::Unknown, false, format!("{product} controls the firewall on this computer. Allow Tether Link there, or ask your administrator."))
    } else if v["enabled"] == "False" {
        (State::Off, false, "Windows Firewall is off for this network.".into())
    } else if v["enabled"] != "True" {
        (State::Unknown, true, "Could not read the state of Windows Firewall.".into())
    } else if v["local"] == "False" {
        (State::Closed, false, "Your organization's policy controls Windows Firewall, so only an administrator can allow Tether Link.".into())
    } else if list("ports").contains(&port.to_string()) {
        (State::Open, false, format!("Windows Firewall allows port {port}."))
    } else {
        (State::Closed, true, format!("Windows Firewall has no rule for port {port} yet."))
    };
    Report { admin: admin_text("windows", &product, port, exe), product, state, can_fix, detail }
}

// ---- macOS ----
const MAC: &str = "/usr/libexec/ApplicationFirewall/socketfilterfw";
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
fn mac_rule(exe: &str) -> String {
    format!("sudo {MAC} --add {0} && sudo {MAC} --unblockapp {0}", sh_quote(exe))
}
pub fn read_macos(global: &str, block_all: &str, app: &str, port: u16, exe: &str) -> Report {
    let (g, b, a) = (global.to_lowercase(), block_all.to_lowercase(), app.to_lowercase());
    let (state, can_fix, detail) = if g.contains("disabled") {
        (State::Off, false, "The macOS firewall is off.".to_string())
    } else if !g.contains("enabled") {
        (State::Unknown, false, "Could not read the state of the macOS firewall.".into())
    } else if b.contains("enabled") || b.contains("set to block") {
        (State::Closed, false, "The macOS firewall blocks all incoming connections. This may be set by your organization.".into())
    } else if a.contains("permitted") {
        (State::Open, false, "The macOS firewall allows Tether Link.".into())
    } else {
        (State::Closed, true, "The macOS firewall does not allow Tether Link yet.".into())
    };
    Report { product: "macOS firewall".into(), state, can_fix, detail, admin: admin_text("macos", "macOS firewall", port, exe) }
}

// ---- Linux ----
const HELPER: &str = "/usr/lib/tether-link/firewall";
pub fn read_linux(ufw_conf: &str, firewalld: bool, opened: &str, helper: bool, port: u16, exe: &str) -> Report {
    let product = if ufw_conf.lines().any(|l| l.trim() == "ENABLED=yes") { "ufw" } else if firewalld { "firewalld" } else { "none" };
    let mine = opened.lines().any(|l| l.trim() == port.to_string());
    let (state, can_fix, detail) = match product {
        "none" => (State::Off, false, "No firewall that Tether Link recognizes is on.".to_string()),
        p if mine => (State::Open, false, format!("Tether Link opened port {port} in {p}.")),
        // Rules made by hand can only be read by an administrator.
        p => (State::Closed, helper, format!("{p} is on, and Tether Link has not opened port {port} in it.")),
    };
    let name = if product == "none" { "none recognized" } else { product };
    Report { product: name.into(), state, can_fix, detail, admin: admin_text("linux", product, port, exe) }
}

pub fn report(port: u16) -> Report {
    let exe = exe();
    match std::env::consts::OS {
        "windows" => read_windows(&out("powershell", &["-NoProfile", "-NonInteractive", "-Command", WIN_PROBE]).unwrap_or_default(), port, &exe),
        "macos" => {
            let get = |a: &[&str]| out(MAC, a).unwrap_or_default();
            read_macos(&get(&["--getglobalstate"]), &get(&["--getblockall"]), &get(&["--getappblocked", &exe]), port, &exe)
        }
        _ => read_linux(
            &std::fs::read_to_string("/etc/ufw/ufw.conf").unwrap_or_default(),
            out("systemctl", &["is-active", "firewalld"]).is_some(),
            &std::fs::read_to_string("/var/lib/tether-link/open-ports").unwrap_or_default(),
            std::path::Path::new(HELPER).exists(),
            port,
            &exe,
        ),
    }
}

/// Opens the port. The system asks the user for an administrator's approval.
pub fn fix(port: u16) -> Result<(), String> {
    let exe = exe();
    let done = match std::env::consts::OS {
        "windows" => {
            let inner = win_rule(port, &exe);
            let outer = format!("$p=Start-Process powershell -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-Command',{}; exit $p.ExitCode", ps_quote(&format!("\"{inner}\"")));
            out("powershell", &["-NoProfile", "-Command", &outer]).is_some()
        }
        "macos" => {
            let cmd = mac_rule(&exe).replace("sudo ", "");
            let script = format!("do shell script \"{}\" with administrator privileges", cmd.replace('\\', "\\\\").replace('"', "\\\""));
            out("osascript", &["-e", &script]).is_some()
        }
        _ => out("pkexec", &[HELPER, "open", &port.to_string()]).is_some(),
    };
    done.then_some(()).ok_or_else(|| "The firewall was not changed. Ask your computer administrator to make the change shown below.".into())
}

/// Name of the Wi-Fi network this computer is on, when the system will say.
pub fn wifi_name() -> Option<String> {
    let s = match std::env::consts::OS {
        "windows" => ssid_windows(&out("netsh", &["wlan", "show", "interfaces"])?),
        "macos" => out("networksetup", &["-getairportnetwork", "en0"])?.split_once(": ").map(|x| x.1.trim().to_string()),
        _ => ssid_nmcli(&out("nmcli", &["-t", "-f", "ACTIVE,SSID", "device", "wifi", "list", "--rescan", "no"])?),
    }?;
    (!s.is_empty()).then(|| s.chars().filter(|c| !c.is_control()).take(40).collect())
}
fn ssid_nmcli(s: &str) -> Option<String> {
    s.lines().find_map(|l| l.strip_prefix("yes:")).map(|x| x.replace("\\:", ":").replace("\\\\", "\\"))
}
fn ssid_windows(s: &str) -> Option<String> {
    s.lines().find_map(|l| l.trim().strip_prefix("SSID")?.trim_start().strip_prefix(':').map(|x| x.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux() {
        let r = |u: &str, f, o: &str| read_linux(u, f, o, true, 47110, "/usr/bin/tetherlink");
        assert_eq!(r("ENABLED=no\n", false, "").state, State::Off);
        assert_eq!(r("# ENABLED=yes\n", false, "").state, State::Off);
        let closed = r("ENABLED=yes\n", false, "50000\n");
        assert_eq!((closed.state, closed.can_fix), (State::Closed, true));
        assert!(closed.admin.contains("ufw allow proto tcp from 192.168.0.0/16 to any port 47110"));
        assert_eq!(r("ENABLED=yes\n", false, "47110\n").state, State::Open);
        assert_eq!(r("", true, "").product, "firewalld");
    }
    #[test]
    fn windows() {
        let r = |j: &str| read_windows(j, 47110, "C:\\Apps\\it's.exe");
        assert_eq!(r(r#"{"enabled":"False","local":"True","ports":[],"other":[]}"#).state, State::Off);
        let c = r(r#"{"enabled":"True","local":"NotConfigured","ports":[],"other":[]}"#);
        assert_eq!((c.state, c.can_fix), (State::Closed, true));
        assert!(c.admin.contains("'C:\\Apps\\it''s.exe'"));
        assert_eq!(r(r#"{"enabled":"True","local":"True","ports":["47110"],"other":[]}"#).state, State::Open);
        assert!(!r(r#"{"enabled":"True","local":"False","ports":[],"other":[]}"#).can_fix); // group policy
        assert_eq!(r(r#"{"enabled":"True","local":"True","ports":[],"other":["Norton"]}"#).product, "Norton");
        assert_eq!(r("").state, State::Unknown);
    }
    #[test]
    fn macos() {
        let r = |g: &str, b: &str, a: &str| read_macos(g, b, a, 47110, "/Applications/Tether Link.app").state;
        assert_eq!(r("Firewall is disabled. (State = 0)", "", ""), State::Off);
        assert_eq!(r("Firewall is enabled. (State = 1)", "Block all DISABLED!", "Incoming connections are permitted"), State::Open);
        assert_eq!(r("Firewall is enabled. (State = 1)", "Block all DISABLED!", "not part of the firewall"), State::Closed);
        assert_eq!(r("", "", ""), State::Unknown);
    }
    #[test]
    fn wifi_names() {
        assert_eq!(ssid_nmcli("no:A\nyes:My\\:Net\n").as_deref(), Some("My:Net"));
        assert_eq!(ssid_windows("  Name : Wi-Fi\n  SSID                   : Home\n  BSSID : x\n").as_deref(), Some("Home"));
        assert_eq!(ssid_nmcli("no:A\n"), None);
    }
}
