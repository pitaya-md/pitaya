use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

fn compute(body: &str) -> Value {
    let host = vault();
    obsidian(
        &host,
        &format!(
            "async onload() {{
                const {{ subtle }} = crypto;
                const seen = {{}};
                const bytes = (hex) => new Uint8Array(hex.match(/../g)?.map((byte) => parseInt(byte, 16)) ?? []);
                const hex = (data) => obsidian.arrayBufferToHex(data);
                const text = (value) => new TextEncoder().encode(value);
                const failure = (work) => work.then(() => 'worked', (error) => error.name);
                {body}
                await this.app.vault.adapter.write('Seen.json', JSON.stringify(seen));
            }}"
        ),
    );
    serde_json::from_str(&host.file("Seen.json").unwrap()).unwrap()
}

/// The values are the published test vectors: FIPS 180, RFC 4231, RFC 6070, RFC 5869, and the test
/// cases 14 and F.2.1 and F.5.1 of the GCM paper and SP 800-38A.
#[test]
fn subtle_crypto_agrees_with_the_published_vectors() {
    let seen = compute(
        "seen.sha1 = hex(await subtle.digest('sha-1', text('abc')));
         seen.sha256 = hex(await subtle.digest({ name: 'SHA-256' }, text('abc')));

         const mac = await subtle.importKey('raw', text('Jefe'), { name: 'HMAC', hash: 'SHA-256' },
             false, ['sign', 'verify']);
         const message = text('what do ya want for nothing?');
         const signature = await subtle.sign('HMAC', mac, message);
         seen.hmac = hex(signature);
         seen.verified = [await subtle.verify('HMAC', mac, signature, message),
             await subtle.verify('HMAC', mac, signature, text('another message'))];

         const password = await subtle.importKey('raw', text('password'), 'PBKDF2', false, ['deriveBits']);
         seen.pbkdf2 = hex(await subtle.deriveBits(
             { name: 'PBKDF2', hash: 'SHA-1', salt: text('salt'), iterations: 4096 }, password, 160));

         const secret = await subtle.importKey('raw', bytes('0b'.repeat(22)), 'HKDF', false, ['deriveBits']);
         seen.hkdf = hex(await subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256',
             salt: bytes('000102030405060708090a0b0c'), info: bytes('f0f1f2f3f4f5f6f7f8f9') }, secret, 336));

         const aes = (name, key) => subtle.importKey('raw', bytes(key), name, true, ['encrypt', 'decrypt']);
         const gcm = await aes('AES-GCM', '00'.repeat(32));
         seen.gcm = hex(await subtle.encrypt(
             { name: 'AES-GCM', iv: new Uint8Array(12) }, gcm, new Uint8Array(16)));
         const block = '6bc1bee22e409f96e93d7e117393172a';
         const cbc = await aes('AES-CBC', '2b7e151628aed2a6abf7158809cf4f3c');
         seen.cbc = hex(await subtle.encrypt(
             { name: 'AES-CBC', iv: bytes('000102030405060708090a0b0c0d0e0f') }, cbc, bytes(block))).slice(0, 32);
         const ctr = await aes('AES-CTR', '2b7e151628aed2a6abf7158809cf4f3c');
         seen.ctr = hex(await subtle.encrypt({ name: 'AES-CTR', length: 64,
             counter: bytes('f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff') }, ctr, bytes(block)));",
    );
    assert_eq!(
        seen,
        json!({
            "sha1": "a9993e364706816aba3e25717850c26c9cd0d89d",
            "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "hmac": "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            "verified": [true, false],
            "pbkdf2": "4b007901b765489abead49d926f721d065a429c1",
            "hkdf": "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf\
                     34007208d5b887185865",
            "gcm": "cea7403d4d606b6e074ec5d3baf39d18d0d1c8a799996bf0265b98b5d48ab919",
            "cbc": "7649abac8119b246cee98e9b12e9197d",
            "ctr": "874d6191b620e3261bef6864990db6ce",
        })
    );
}

#[test]
fn keys_only_do_what_they_were_made_for() {
    let seen = compute(
        "const iv = crypto.getRandomValues(new Uint8Array(16));
         const password = await subtle.importKey('raw', text('open sesame'), 'PBKDF2', false, ['deriveKey']);
         const key = await subtle.deriveKey(
             { name: 'PBKDF2', hash: 'SHA-256', salt: text('salt'), iterations: 1000 }, password,
             { name: 'AES-GCM', length: 256 }, true, ['encrypt', 'decrypt']);
         const additionalData = text('header');
         const locked = await subtle.encrypt({ name: 'AES-GCM', iv, additionalData }, key, text('note'));
         const opened = await subtle.decrypt({ name: 'AES-GCM', iv, additionalData }, key, locked);
         seen.opened = new TextDecoder().decode(opened);
         seen.tampered = await failure(subtle.decrypt({ name: 'AES-GCM', iv }, key, locked));

         const jwk = await subtle.exportKey('jwk', key);
         const again = await subtle.importKey('jwk', jwk, 'AES-GCM', false, ['decrypt']);
         seen.jwk = [jwk.kty, jwk.alg, (await subtle.decrypt(
             { name: 'AES-GCM', iv, additionalData }, again, locked)).byteLength];
         seen.export = await failure(subtle.exportKey('raw', again));
         seen.usage = await failure(subtle.encrypt({ name: 'AES-GCM', iv }, again, text('x')));
         seen.length = await failure(subtle.importKey('raw', new Uint8Array(5), 'AES-GCM', true, ['encrypt']));
         seen.rounds = await failure(subtle.deriveKey(
             { name: 'PBKDF2', hash: 'SHA-256', salt: text('salt'), iterations: 4e9 }, password,
             { name: 'AES-GCM', length: 256 }, true, ['encrypt']));
         seen.pair = await failure(subtle.generateKey({ name: 'RSA-OAEP' }, true, ['encrypt']));
         seen.material = JSON.stringify(key).includes('material');",
    );
    assert_eq!(
        seen,
        json!({
            "opened": "note",
            "tampered": "OperationError",
            "jwk": ["oct", "A256GCM", 4],
            "export": "InvalidAccessError",
            "usage": "InvalidAccessError",
            "length": "DataError",
            "rounds": "OperationError",
            "pair": "NotSupportedError",
            "material": false,
        })
    );
}
