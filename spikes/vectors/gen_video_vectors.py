#!/usr/bin/env python3
"""THROWAWAY spike (kept as the reference for the scheme): writes testvectors/video-v1.json.

The scheme is specified in docs/VIDEO_DESIGN.md, "Identity binding" and "Signaling envelope".
Every key here is a TEST key made from a fixed number, so the file is reproducible. None of them is
anybody's identity. Phase 1 adds Rust (core) and Kotlin (:protocol) tests that check these values.

    python3 spikes/vectors/gen_video_vectors.py > testvectors/video-v1.json
"""
import base64, hashlib, json, struct, sys
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from cryptography import x509
from cryptography.x509.oid import NameOID
import datetime


def b64(b): return base64.urlsafe_b64encode(b).rstrip(b'=').decode()
def key(n): return ec.derive_private_key(n, ec.SECP256R1())
def pub65(k): return k.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)
def pkcs8(k): return k.private_bytes(serialization.Encoding.DER, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())


def cert(k):
    # Like core/src/identity.rs: self-signed, CN=tetherlink, no host or user name. Fixed dates and
    # serial so the fingerprint is reproducible (ECDSA signatures are not, so the DER is stored).
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, 'tetherlink')])
    t = datetime.datetime(1975, 1, 1, tzinfo=datetime.timezone.utc)
    return (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(k.public_key())
            .serial_number(1).not_valid_before(t).not_valid_after(datetime.datetime(4096, 1, 1, tzinfo=datetime.timezone.utc))
            .sign(k, hashes.SHA256()).public_bytes(serialization.Encoding.DER))


A, B, E = key(0xA11CE), key(0xB0B), key(0xE9E9E9)
certA, certB = cert(A), cert(B)
fpA, fpB = hashlib.sha256(certA).digest(), hashlib.sha256(certB).digest()
room = bytes(range(0x10, 0x20))

# ---- identity binding ----
BIND = b'tl-video-bind-v1\x00'
dtls = b'sha-256 BE:CE:8D:CD:99:C6:7B:57:5D:43:5F:E2:F9:2D:A8:20:10:52:B8:C3:41:22:F1:B2:0C:73:33:59:BC:C7:8C:D2'
ts = 1_798_761_600_000  # 2027-01-01T00:00:00Z in ms
nonce16 = bytes(range(0x40, 0x50))
role = 0  # 0 = offer (caller), 1 = answer (callee)
blob = BIND + room + fpA + fpB + bytes([role]) + struct.pack('>Q', ts) + nonce16 + struct.pack('>H', len(dtls)) + dtls
sig = A.sign(blob, ec.ECDSA(hashes.SHA256()))
A.public_key().verify(sig, blob, ec.ECDSA(hashes.SHA256()))

# ---- signaling envelope ----
ENV = b'tl-video-env-v1\x00'
seq = 7
ts_env = ts + 1234
e_pub = pub65(E)
header = ENV + fpA + fpB + room + struct.pack('>Q', seq) + struct.pack('>Q', ts_env) + e_pub
z1 = E.exchange(ec.ECDH(), B.public_key())   # ephemeral(sender) x static(recipient)
z2 = A.exchange(ec.ECDH(), B.public_key())   # static(sender) x static(recipient)
assert z1 == B.exchange(ec.ECDH(), E.public_key()) and z2 == B.exchange(ec.ECDH(), A.public_key())
info = ENV + fpA + fpB + e_pub
k = HKDF(algorithm=hashes.SHA256(), length=32, salt=room, info=info).derive(z1 + z2)
n12 = bytes(range(0x60, 0x6c))
plain = json.dumps({'t': 'video.offer', 'sdp': 'v=0\r\n...', 'bind': {'ts': ts, 'nonce': b64(nonce16), 'sig': b64(sig)}},
                   separators=(',', ':')).encode()
ct = AESGCM(k).encrypt(n12, plain, header)
assert AESGCM(k).decrypt(n12, ct, header) == plain
tampered = bytearray(ct); tampered[5] ^= 1

out = {
    'note': 'TEST KEYS ONLY, generated from fixed numbers by spikes/vectors/gen_video_vectors.py. See docs/VIDEO_DESIGN.md.',
    'keyA_pkcs8': b64(pkcs8(A)), 'certA': b64(certA), 'fpA': b64(fpA),
    'keyB_pkcs8': b64(pkcs8(B)), 'certB': b64(certB), 'fpB': b64(fpB),
    'room': b64(room),
    'bind': {'dtls': dtls.decode(), 'role': role, 'ts': ts, 'nonce': b64(nonce16), 'blob': b64(blob), 'sig': b64(sig),
             'checks': 'sig verifies with certA over blob; changing any of room, fpA, fpB, role, ts, nonce or dtls must fail'},
    'envelope': {'ephKey_pkcs8': b64(pkcs8(E)), 'ephPub': b64(e_pub), 'seq': seq, 'ts': ts_env, 'header': b64(header),
                 'ecdhEphStatic': b64(z1), 'ecdhStaticStatic': b64(z2), 'hkdfInfo': b64(info), 'key': b64(k),
                 'nonce': b64(n12), 'plaintext': plain.decode(), 'ciphertext': b64(ct), 'tamperedCiphertext': b64(bytes(tampered))},
}
json.dump(out, sys.stdout, indent=1)
print()
