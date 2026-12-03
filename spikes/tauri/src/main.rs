//! THROWAWAY spike. Opens probe.html in a Tauri window with media turned on, prints the JSON result.
//! --mock: WebKit's synthetic devices, and permission is granted. Without it every capture is denied,
//! so this spike never opens a real camera, microphone or screen.
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
fn video_spike_result(app: tauri::AppHandle, json: String) {
    println!("{json}");
    app.exit(0);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mock = args.iter().any(|a| a == "--mock");
    let display = args.iter().any(|a| a == "--display");
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![video_spike_result])
        .setup(move |app| {
            let url = if display { "probe.html?gdm" } else { "probe.html" };
            let w = WebviewWindowBuilder::new(app, "main", WebviewUrl::App(url.into())).inner_size(320., 200.).build()?;
            #[cfg(target_os = "linux")]
            w.with_webview(move |wv| {
                use webkit2gtk::{PermissionRequestExt, SettingsExt, WebViewExt};
                let v = wv.inner();
                let s = WebViewExt::settings(&v).unwrap();
                s.set_enable_media_stream(true);
                s.set_enable_webrtc(true);
                s.set_enable_mock_capture_devices(mock);
                features(&s, mock);
                v.connect_permission_request(move |_, req| {
                    if mock { req.allow() } else { req.deny() }
                    true
                });
                if display {
                    let v2 = v.clone();
                    gtk_timeout(move || {
                        v2.evaluate_javascript("window.__gdmCalled || (window.__gdm && (window.__gdmCalled = 1, window.__gdm())); 1", None, None, None::<&webkit2gtk::gio::Cancellable>, |_| {});
                    });
                }
            })?;
            let _ = app.get_webview_window("main");
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("spike");
}

#[cfg(target_os = "linux")]
fn gtk_timeout(f: impl Fn() + 'static) {
    webkit2gtk::glib::timeout_add_local(std::time::Duration::from_secs(1), move || { f(); webkit2gtk::glib::ControlFlow::Continue });
}

#[cfg(target_os = "linux")]
fn features(s: &webkit2gtk::Settings, mock: bool) {
    use std::ffi::{c_void, CStr, c_char};
    use webkit2gtk::glib::translate::ToGlibPtr;
    extern "C" {
        fn webkit_settings_get_all_features() -> *mut c_void;
        fn webkit_feature_list_get_length(l: *mut c_void) -> usize;
        fn webkit_feature_list_get(l: *mut c_void, i: usize) -> *mut c_void;
        fn webkit_feature_get_identifier(f: *mut c_void) -> *const c_char;
        fn webkit_settings_set_feature_enabled(s: *mut c_void, f: *mut c_void, on: i32);
    }
    unsafe {
        let sp: *mut webkit2gtk::ffi::WebKitSettings = s.to_glib_none().0;
        let l = webkit_settings_get_all_features();
        for i in 0..webkit_feature_list_get_length(l) {
            let f = webkit_feature_list_get(l, i);
            let id = CStr::from_ptr(webkit_feature_get_identifier(f)).to_string_lossy();
            if id == "GetUserMediaRequiresFocus" || id == "MockCaptureDevicesPrompt" { webkit_settings_set_feature_enabled(sp as _, f, 0); }
            if mock && id == "MockCaptureDevices" { webkit_settings_set_feature_enabled(sp as _, f, 1); }
        }
    }
}
