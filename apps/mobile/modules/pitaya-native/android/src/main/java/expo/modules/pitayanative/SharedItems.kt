package expo.modules.pitayanative

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Parcelable
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileOutputStream
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

/** Why something from another app was not taken. The message is for the person. */
class ShareRefused(message: String) : Exception(message)

/**
 * What other apps shared and no note has yet. Each item is a folder with its files and an
 * `item.json`. It gets its real name once it is complete, so what a crash leaves is never an item.
 */
object SharedItems {
  private const val MOST_BYTES = 200L * 1024 * 1024
  private const val MOST_FILES = 50
  private const val MOST_TEXT = 2_000_000
  private const val MOST_NAME = 200
  private const val PARTIAL = ".new-"
  private const val INDEX = "item.json"

  private fun folder(context: Context) = File(context.noBackupFilesDir, "shared-items")

  /** As a list in JSON, the oldest first. */
  fun read(context: Context): String {
    val items = JSONArray()
    for (item in folder(context).listFiles().orEmpty().sortedBy { it.name }) {
      val index = File(item, INDEX)
      if (item.name.startsWith(PARTIAL) || !index.isFile) continue
      items.put(JSONObject(index.readText()).put("id", item.name).put("folder", item.path))
    }
    return items.toString()
  }

  fun forget(context: Context, id: String) {
    val item = folder(context).listFiles().orEmpty().find { it.name == id } ?: return
    // The index goes first: without it the rest is no item.
    check(File(item, INDEX).delete()) { "The shared item could not be removed." }
    item.deleteRecursively()
  }

  /** Copies all of it, because the other app lends its files only to the activity that got them. */
  @Synchronized
  fun take(context: Context, intent: Intent, isCancelled: () -> Boolean) {
    val folder = folder(context)
    folder.listFiles().orEmpty().filter { it.name.startsWith(PARTIAL) }.forEach { it.deleteRecursively() }
    val partial = File(folder, PARTIAL + UUID.randomUUID())
    try {
      if (!partial.mkdirs()) throw ShareRefused("There is no room on this phone to save this.")
      val text = text(intent)
      val files = files(context, intent, partial, isCancelled)
      if (text.isBlank() && files.length() == 0) throw ShareRefused("There is nothing to save in this.")
      val item = JSONObject().put("text", text).put("title", title(intent)).put("files", files)
      write(File(partial, INDEX)) { it.write(item.toString().toByteArray()) }
      if (isCancelled()) return
      val name = "%013d-%s".format(System.currentTimeMillis(), UUID.randomUUID())
      if (!partial.renameTo(File(folder, name))) throw ShareRefused("Pitaya could not save this.")
    } finally {
      partial.deleteRecursively()
    }
  }

  private fun text(intent: Intent): String {
    val one = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)
    val text = one?.toString()
      ?: intent.getCharSequenceArrayListExtra(Intent.EXTRA_TEXT)?.joinToString("\n\n")
      ?: ""
    if (text.length > MOST_TEXT) throw ShareRefused("This text is too long to save.")
    return text
  }

  private fun title(intent: Intent): String {
    val title = intent.getStringExtra(Intent.EXTRA_SUBJECT) ?: intent.getStringExtra(Intent.EXTRA_TITLE)
    return title.orEmpty().take(MOST_NAME)
  }

  private fun files(
    context: Context,
    intent: Intent,
    folder: File,
    isCancelled: () -> Boolean,
  ): JSONArray {
    val sources = sources(intent)
    if (sources.size > MOST_FILES) throw ShareRefused("Share up to $MOST_FILES files at a time.")
    var room = MOST_BYTES
    val files = JSONArray()
    sources.forEachIndexed { index, source ->
      refuseOwn(context, source)
      val type = context.contentResolver.getType(source) ?: intent.type.orEmpty()
      val target = File(folder, index.toString())
      room -= copy(context, source, target, room, isCancelled)
      files.put(
        JSONObject()
          .put("name", name(context, source, type, index))
          .put("type", type)
          .put("file", index.toString()),
      )
    }
    return files
  }

  @Suppress("DEPRECATION")
  private fun sources(intent: Intent): List<Uri> {
    val several = intent.action == Intent.ACTION_SEND_MULTIPLE
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
      return if (several) {
        intent.getParcelableArrayListExtra<Parcelable>(Intent.EXTRA_STREAM).orEmpty().filterIsInstance<Uri>()
      } else {
        listOfNotNull(intent.getParcelableExtra<Parcelable>(Intent.EXTRA_STREAM) as? Uri)
      }
    }
    return if (several) {
      intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java).orEmpty().filterNotNull()
    } else {
      listOfNotNull(intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java))
    }
  }

  /** Another app must not make this one read its own files for it. */
  private fun refuseOwn(context: Context, source: Uri) {
    val provider = source.authority?.substringAfterLast('@')
      ?.let { context.packageManager.resolveContentProvider(it, 0) }
    val isForeign = source.scheme == ContentResolver.SCHEME_CONTENT &&
      provider != null && provider.packageName != context.packageName
    if (!isForeign) throw ShareRefused("Pitaya cannot read what this app shared.")
  }

  private fun copy(
    context: Context,
    source: Uri,
    target: File,
    room: Long,
    isCancelled: () -> Boolean,
  ): Long {
    val input = context.contentResolver.openInputStream(source)
      ?: throw ShareRefused("Pitaya cannot read what this app shared.")
    var copied = 0L
    input.use {
      write(target) { output ->
        val buffer = ByteArray(64 * 1024)
        while (!isCancelled()) {
          val count = it.read(buffer)
          if (count < 0) break
          copied += count
          if (copied > room) throw ShareRefused("Share up to 200 MB at a time.")
          output.write(buffer, 0, count)
        }
      }
    }
    return copied
  }

  private fun write(target: File, fill: (FileOutputStream) -> Unit) {
    FileOutputStream(target).use {
      fill(it)
      it.fd.sync()
    }
  }

  private fun name(context: Context, source: Uri, type: String, index: Int): String {
    val given = givenName(context, source).substringAfterLast('/')
    val ending = MimeTypeMap.getSingleton().getExtensionFromMimeType(type)
    val name = given.ifBlank { "Shared file ${index + 1}" }
    val known = name.substringAfterLast('.', "")
    val complete = if (known.isEmpty() && ending != null) "$name.$ending" else name
    return complete.takeLast(MOST_NAME)
  }

  /** Not every app answers this question, and its file is good all the same. */
  private fun givenName(context: Context, source: Uri): String = try {
    context.contentResolver
      .query(source, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
      ?.use { if (it.moveToFirst() && !it.isNull(0)) it.getString(0) else null }
      .orEmpty()
  } catch (error: RuntimeException) {
    Log.w("PitayaShare", "a shared file has no name", error)
    ""
  }
}
