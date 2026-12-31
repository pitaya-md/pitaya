import CryptoKit
import Foundation

enum PitayaCrypto {
  static func aesGcmSeal(key: Data, nonce: Data, plaintext: Data) throws -> Data {
    let box = try AES.GCM.seal(plaintext, using: SymmetricKey(data: key), nonce: AES.GCM.Nonce(data: nonce))
    return box.ciphertext + box.tag
  }

  static func aesGcmOpen(key: Data, nonce: Data, ciphertext: Data, tag: Data) throws -> Data {
    let box = try AES.GCM.SealedBox(nonce: AES.GCM.Nonce(data: nonce), ciphertext: ciphertext, tag: tag)
    return try AES.GCM.open(box, using: SymmetricKey(data: key))
  }

  static func hkdfSha256(ikm: Data, salt: Data, info: String, length: Int) -> Data {
    let key = HKDF<SHA256>.deriveKey(
      inputKeyMaterial: SymmetricKey(data: ikm),
      salt: salt,
      info: Data(info.utf8),
      outputByteCount: length
    )
    return key.withUnsafeBytes { Data($0) }
  }

  static func x25519PublicKey(privateKey: Data) throws -> Data {
    try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: privateKey).publicKey.rawRepresentation
  }

  static func x25519SharedSecret(privateKey: Data, publicKey: Data) throws -> Data {
    let secret = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: privateKey)
      .sharedSecretFromKeyAgreement(with: Curve25519.KeyAgreement.PublicKey(rawRepresentation: publicKey))
    return secret.withUnsafeBytes { Data($0) }
  }

  static func sha256(data: Data) -> Data {
    Data(SHA256.hash(data: data))
  }
}
