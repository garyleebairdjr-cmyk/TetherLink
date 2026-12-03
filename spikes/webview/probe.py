#!/usr/bin/env python3
"""THROWAWAY spike: runs probe.html in the system WebKitGTK 4.1 (the library Tauri uses on Linux).

    python3 spikes/webview/probe.py [--mock] [--no-webrtc] [--display]

--mock uses WebKit's mock capture devices (synthetic camera, microphone and screen). Without it the
getUserMedia/getDisplayMedia steps are denied, so no real device is ever opened by this probe.
"""
import http.server, json, os, sys, threading
import gi
gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import GLib, Gtk, WebKit2

HERE = os.path.dirname(os.path.abspath(__file__))
mock = '--mock' in sys.argv
result = {}

class H(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k): super().__init__(*a, directory=HERE, **k)
    def log_message(self, *a): pass
    def do_POST(self):
        result['r'] = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.send_response(204); self.end_headers(); GLib.idle_add(Gtk.main_quit)

srv = http.server.HTTPServer(('127.0.0.1', 0), H)
threading.Thread(target=srv.serve_forever, daemon=True).start()

s = WebKit2.Settings()
s.set_enable_webrtc('--no-webrtc' not in sys.argv)
s.set_enable_media_stream(True)
s.set_enable_mock_capture_devices(mock)
s.set_property('webrtc-udp-ports-range', '40000:40100')
fl = WebKit2.Settings.get_all_features()
for i in range(fl.get_length()):
    f = fl.get(i)
    if f.get_identifier() in ('GetUserMediaRequiresFocus', 'MockCaptureDevicesPrompt'):
        s.set_feature_enabled(f, False)
    if mock and f.get_identifier() == 'MockCaptureDevices':
        s.set_feature_enabled(f, True)
v = WebKit2.WebView(settings=s)

def perm(_v, req):
    # Allow only when the devices are WebKit's mock ones; deny anything real.
    (req.allow if mock else req.deny)()
    return True
v.connect('permission-request', perm)
w = Gtk.Window(); w.set_default_size(320, 200); w.add(v); w.show_all()
gdm = '--display' in sys.argv
v.load_uri(f'http://127.0.0.1:{srv.server_port}/probe.html' + ('?gdm' if gdm else ''))
if gdm:
    # Called from the embedder, as Tauri would on a button press; WebKit treats it as a user gesture.
    def go():
        # Retried each second until the page is ready; the call itself runs synchronously in this script.
        v.evaluate_javascript('window.__gdmCalled || (window.__gdm && (window.__gdmCalled = 1, window.__gdm())); 1', -1, None, None, None, None, None)
        return True
    v.connect('load-changed', lambda _v, e: e == WebKit2.LoadEvent.FINISHED and GLib.timeout_add(1000, go))
GLib.timeout_add_seconds(90, Gtk.main_quit)
Gtk.main()
print(json.dumps(result.get('r', {'error': 'timeout'}), indent=1))
