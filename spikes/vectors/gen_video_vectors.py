#!/usr/bin/env python3
"""Writes testvectors/video-v1.json: the reference for the video-call handshake, envelope and binding.

The scheme is specified in docs/VIDEO_DESIGN.md (sections 3 and 4) and docs/PROTOCOL.md.
Every key here is a TEST key made from a fixed number, so the file is reproducible. None of them is
anybody's identity. core/src/peer.rs and android/protocol (VideoCrypto) check these values.

    python3 spikes/vectors/gen_video_vectors.py > testvectors/video-v1.json

Certificates and ECDSA signatures are randomized, so a rerun makes a new, equally valid file;
every section of one file must come from the same run.
"""
import base64, datetime, hashlib, json, struct, sys
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from cryptography.x509.oid import NameOID


def b64(b): return base64.urlsafe_b64encode(b).rstrip(b'=').decode()
def key(n): return ec.derive_private_key(n, ec.SECP256R1())
def pub65(k): return k.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)
def pkcs8(k): return k.private_bytes(serialization.Encoding.DER, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
def sign(k, m):
    s = k.sign(m, ec.ECDSA(hashes.SHA256())); k.public_key().verify(s, m, ec.ECDSA(hashes.SHA256())); return s


def cert(k):
    # Like core/src/identity.rs: self-signed, CN=tetherlink, no host or user name.
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, 'tetherlink')])
    t = datetime.datetime(1975, 1, 1, tzinfo=datetime.timezone.utc)
    return (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(k.public_key())
            .serial_number(1).not_valid_before(t).not_valid_after(datetime.datetime(4096, 1, 1, tzinfo=datetime.timezone.utc))
            .sign(k, hashes.SHA256()).public_bytes(serialization.Encoding.DER))


A, B = key(0xA11CE), key(0xB0B)          # identities (A calls B)
EA, EB = key(0xE9E9E9), key(0xE8E8E8)    # one call's ephemeral keys
certA, certB = cert(A), cert(B)
fpA, fpB = hashlib.sha256(certA).digest(), hashlib.sha256(certB).digest()
room = bytes(range(0x10, 0x20))
ts = 1_798_761_600_000  # 2027-01-01T00:00:00Z in ms
ephA, ephB = pub65(EA), pub65(EB)

# ---- handshake: each side signs its ephemeral key; B's signature also covers A's ----
HS = b'tl-video-hs-v1\x00'
def hs(room, frm, to, role, ts, eph, peer_eph):
    return HS + room + frm + to + bytes([role]) + struct.pack('>Q', ts) + eph + peer_eph
hsA = hs(room, fpA, fpB, 0, ts, ephA, b'\x00' * 65)
hsB = hs(room, fpB, fpA, 1, ts + 40, ephB, ephA)
sigA, sigB = sign(A, hsA), sign(B, hsB)

# ---- keys: one per direction ----
ENV = b'tl-video-env-v1\x00'
z = EA.exchange(ec.ECDH(), EB.public_key())
assert z == EB.exchange(ec.ECDH(), EA.public_key())
info = ENV + fpA + fpB + ephA + ephB
okm = HKDF(algorithm=hashes.SHA256(), length=64, salt=room, info=info).derive(z)
kAB, kBA = okm[:32], okm[32:]

# ---- envelope from A to B ----
seq = 7
header = ENV + fpA + fpB + room + struct.pack('>Q', seq)
nonce = b'\x00' * 4 + struct.pack('>Q', seq)
plain = b'{"t":"video.ring","kind":"video"}'
ct = AESGCM(kAB).encrypt(nonce, plain, header)
tampered = bytearray(ct); tampered[3] ^= 1

# ---- binding of the DTLS fingerprint (inside the offer/answer) ----
BIND = b'tl-video-bind-v1\x00'
dtls = b'sha-256 BE:CE:8D:CD:99:C6:7B:57:5D:43:5F:E2:F9:2D:A8:20:10:52:B8:C3:41:22:F1:B2:0C:73:33:59:BC:C7:8C:D2'
nonce16 = bytes(range(0x40, 0x50))
blob = BIND + room + fpA + fpB + bytes([0]) + struct.pack('>Q', ts) + nonce16 + struct.pack('>H', len(dtls)) + dtls
sigBind = sign(A, blob)

# ---- safety number: 60 digits from both fingerprints, sorted, so both sides show the same ----
lo, hi = sorted([fpA, fpB])
h = hashlib.sha512(b'tl-safety-v1\x00' + lo + hi).digest()
digits = ''.join(f'{int.from_bytes(h[i*5:i*5+5], "big") % 100000:05d}' for i in range(12))

# ---- contact pairing: A shows the QR or listens, B connects (labels differ from phone pairing) ----
import hmac
secret = bytes(range(0x70, 0x90))
nA, nB = bytes(range(0x90, 0xb0)), bytes(range(0xb0, 0xd0))
def mac(label): return hmac.new(secret, label + fpA + fpB, hashlib.sha256).digest()
commitB = hashlib.sha256(b'tl1-peer-commit' + nB).digest()
hc = hashlib.sha256(b'tl1-peer-code' + fpA + fpB + nA + nB).digest()
peer_pairing = {'secret': b64(secret), 'proofB': b64(mac(b'tl1-peer-b')), 'proofA': b64(mac(b'tl1-peer-a')),
                'nonceA': b64(nA), 'nonceB': b64(nB), 'commitB': b64(commitB), 'code': f'{int.from_bytes(hc[:4], "big") % 1000000:06d}'}

out = {
    'note': 'TEST KEYS ONLY, generated from fixed numbers by spikes/vectors/gen_video_vectors.py. See docs/VIDEO_DESIGN.md.',
    'keyA_pkcs8': b64(pkcs8(A)), 'certA': b64(certA), 'fpA': b64(fpA),
    'keyB_pkcs8': b64(pkcs8(B)), 'certB': b64(certB), 'fpB': b64(fpB),
    'room': b64(room), 'ts': ts,
    'handshake': {'ephA_pkcs8': b64(pkcs8(EA)), 'ephA': b64(ephA), 'ephB_pkcs8': b64(pkcs8(EB)), 'ephB': b64(ephB),
                  'blobA': b64(hsA), 'sigA': b64(sigA), 'tsB': ts + 40, 'blobB': b64(hsB), 'sigB': b64(sigB),
                  'ecdh': b64(z), 'hkdfInfo': b64(info), 'keyAB': b64(kAB), 'keyBA': b64(kBA)},
    'envelope': {'from': 'A', 'seq': seq, 'header': b64(header), 'nonce': b64(nonce), 'plaintext': plain.decode(),
                 'ciphertext': b64(ct), 'tamperedCiphertext': b64(bytes(tampered))},
    'bind': {'dtls': dtls.decode(), 'role': 0, 'ts': ts, 'nonce': b64(nonce16), 'blob': b64(blob), 'sig': b64(sigBind)},
    'safetyNumber': digits,
    'peerPairing': peer_pairing,
}
json.dump(out, sys.stdout, indent=1)
print()
