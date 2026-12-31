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
}
