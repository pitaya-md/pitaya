package app.pitaya.core

import android.content.ClipData
import android.content.ClipDescription
import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.util.Log
import java.io.File

/** What a keyboard may put into a note besides text. */
internal val PICTURE_TYPES = arrayOf("image/png", "image/jpeg", "image/gif", "image/webp", "image/heic")

/** A picture that another app lends to this one. `release` gives it back. */
class PastedPicture(
  private val uri: Uri, val mimeType: String, private val release: () -> Unit = {},
) {
  /** Keeps it where the app can read it later. Blocks. */
  fun save(context: Context): File? = try {
    val file = File.createTempFile("pasted", null, context.cacheDir)
    val source = context.contentResolver.openInputStream(uri) ?: error("The picture is gone")
    source.use { from -> file.outputStream().use(from::copyTo) }
    file
  } catch (error: Exception) {
    Log.w("PitayaNote", "A picture cannot be pasted", error)
    null
  } finally {
    release()
  }

  companion object {
    /** A picture without text, as on the desktop. */
    fun of(clip: ClipData, resolver: ContentResolver): PastedPicture? {
      val items = (0 until clip.itemCount).map(clip::getItemAt)
      if (items.any { !it.text.isNullOrBlank() }) return null
      val uri = items.firstNotNullOfOrNull { it.uri } ?: return null
      // A path could be a private file of this app, which only its own code may read.
      if (uri.scheme != ContentResolver.SCHEME_CONTENT) return null
      val type = typeOf(clip.description) ?: resolver.getType(uri)?.takeIf(PICTURE_TYPES::contains)
      return type?.let { PastedPicture(uri, it) }
    }

    fun typeOf(description: ClipDescription) = PICTURE_TYPES.find(description::hasMimeType)
  }
}
