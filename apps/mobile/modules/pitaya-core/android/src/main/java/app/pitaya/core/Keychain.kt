package app.pitaya.core

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import app.pitaya.core.rust.KeychainFailure
import app.pitaya.core.rust.PhoneKeychain
import java.io.File
import java.io.FileNotFoundException
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val STORE = "AndroidKeyStore"
private const val KEY = "app.pitaya.core"
private const val CIPHER = "AES/GCM/NoPadding"
private const val NONCE_BYTES = 12
private const val TAG_BITS = 128

/**
 * One file for each entry, out of backups and sealed with a key that never leaves the secure part of
 * the phone.
 */
class Keychain(context: Context) : PhoneKeychain {
  private val folder = File(context.noBackupFilesDir, "pitaya-core").apply { mkdirs() }

  private fun file(name: String): AtomicFile {
    val hash = MessageDigest.getInstance("SHA-256").digest(name.toByteArray())
    return AtomicFile(File(folder, hash.joinToString("") { "%02x".format(it) }))
  }

  @Synchronized
  private fun key(): SecretKey {
    val store = KeyStore.getInstance(STORE).apply { load(null) }
    (store.getKey(KEY, null) as? SecretKey)?.let { return it }
    val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    val shape = KeyGenParameterSpec.Builder(KEY, purposes)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .build()
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE)
    return generator.apply { init(shape) }.generateKey()
  }

  /**
   * The phone can lose the key, such as after a restore. What it sealed is gone then, so it counts as
   * missing and the person signs in again. Any other failure may pass, so it stays an error.
   */
  override fun read(name: String): ByteArray? = attempt {
    val sealed = try {
      file(name).readFully()
    } catch (_: FileNotFoundException) {
      return@attempt null
    }
    try {
      open(name, sealed)
    } catch (_: AEADBadTagException) {
      file(name).delete()
      null
    } catch (_: KeyPermanentlyInvalidatedException) {
      KeyStore.getInstance(STORE).apply { load(null) }.deleteEntry(KEY)
      file(name).delete()
      null
    }
  }

  private fun open(name: String, sealed: ByteArray): ByteArray {
    if (sealed.size < NONCE_BYTES) throw AEADBadTagException("the entry is too short")
    val cipher = Cipher.getInstance(CIPHER)
    val nonce = GCMParameterSpec(TAG_BITS, sealed, 0, NONCE_BYTES)
    cipher.init(Cipher.DECRYPT_MODE, key(), nonce)
    cipher.updateAAD(name.toByteArray())
    return cipher.doFinal(sealed, NONCE_BYTES, sealed.size - NONCE_BYTES)
  }

  override fun write(name: String, value: ByteArray): Unit = attempt {
    val cipher = Cipher.getInstance(CIPHER)
    cipher.init(Cipher.ENCRYPT_MODE, key())
    cipher.updateAAD(name.toByteArray())
    val sealed = cipher.iv + cipher.doFinal(value)
    val file = file(name)
    val stream = file.startWrite()
    try {
      stream.write(sealed)
    } catch (error: Exception) {
      file.failWrite(stream)
      throw error
    }
    file.finishWrite(stream)
  }

  override fun remove(name: String): Unit = attempt { file(name).delete() }

  private fun <T> attempt(work: () -> T): T = try {
    work()
  } catch (error: Exception) {
    throw KeychainFailure.Refused(error.message ?: error.javaClass.simpleName)
  }
}
