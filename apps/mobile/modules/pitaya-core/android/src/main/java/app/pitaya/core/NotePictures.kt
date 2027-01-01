package app.pitaya.core

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.util.LruCache
import android.util.Size
import androidx.annotation.RequiresApi
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.util.concurrent.Executors

/** How many bytes of pictures stay in memory, which is a few screens. */
private const val MOST_KEPT = 64 * 1024 * 1024

/** Larger pictures take long to read, also when they show small. */
private const val MOST_PIXELS = 120_000_000L
private const val MOST_WEB_BYTES = 32 * 1024 * 1024
private const val WEB_TIMEOUT = 15_000

/** The pictures of the open note, by what its source calls them. They load when they come near the screen. */
internal class NotePictures(private val listener: Listener) {
  interface Listener {
    /** The one who hears this answers with [NotePictures.locate]. */
    fun onPictureWanted(name: String)

    /** The size of a picture is known now, or that it cannot show. */
    fun onPictureRead(name: String)

    fun onPictureReady()
  }

  private class Picture(val source: Source, val size: Size?)

  private class Source(val location: String, val isWeb: Boolean)

  private val pictures = HashMap<String, Picture>()
  private val loading = HashMap<String, (Size) -> Int>()
  private val bitmaps = object : LruCache<String, Bitmap>(MOST_KEPT) {
    override fun sizeOf(name: String, bitmap: Bitmap) = bitmap.allocationByteCount
  }

  /** What was asked for another note has another number. */
  private var generation = 0

  fun clear() {
    generation++
    pictures.clear()
    loading.clear()
    bitmaps.evictAll()
  }

  /** In its own pixels. `null` until the picture was read. */
  fun size(name: String): Size? = pictures[name]?.size

  fun isBroken(name: String) = pictures[name]?.let { it.size == null } ?: false

  /** Loads the picture when it is not in memory. `shownWidth` says how wide one of some size shows. */
  fun bitmap(name: String, shownWidth: (Size) -> Int): Bitmap? {
    val bitmap = bitmaps.get(name)
    val known = pictures[name]
    val size = known?.size
    val isEnough = bitmap != null && size != null && bitmap.width >= minOf(shownWidth(size), size.width)
    if (isEnough || isBroken(name) || name in loading) return bitmap
    loading[name] = shownWidth
    when {
      known != null -> load(name, known.source, shownWidth)
      name.startsWith("https://") || name.startsWith("http://") -> load(name, Source(name, true), shownWidth)
      else -> listener.onPictureWanted(name)
    }
    return bitmap
  }

  /** `location` is the path of the file, or `null` when there is none. */
  fun locate(name: String, location: String?) {
    val shownWidth = loading[name] ?: return
    if (name in pictures) return
    val source = Source(location.orEmpty(), false)
    if (location == null) finish(name, source, null) else load(name, source, shownWidth)
  }

  private fun load(name: String, source: Source, shownWidth: (Size) -> Int) {
    val asked = generation
    WORKERS.execute {
      val read = try {
        read(source, shownWidth)
      } catch (error: Exception) {
        broken(error)
      } catch (error: OutOfMemoryError) {
        broken(error)
      }
      MAIN.post { if (asked == generation) finish(name, source, read) }
    }
  }

  /** An address, a file or its size can fail in many ways, and none of them may close the app. */
  private fun broken(error: Throwable): Nothing? {
    Log.w("PitayaNote", "A picture cannot show", error)
    return null
  }

  private fun finish(name: String, source: Source, read: Pair<Size, Bitmap>?) {
    loading.remove(name)
    val isNew = name !in pictures
    pictures[name] = Picture(source, read?.first)
    if (read != null) bitmaps.put(name, read.second)
    if (isNew || read == null) listener.onPictureRead(name) else listener.onPictureReady()
  }

  private companion object {
    val MAIN = Handler(Looper.getMainLooper())
    val WORKERS = Executors.newFixedThreadPool(2) { work ->
      Thread(work, "note-pictures").apply {
        isDaemon = true
        priority = Thread.MIN_PRIORITY
      }
    }

    fun read(source: Source, shownWidth: (Size) -> Int): Pair<Size, Bitmap> {
      val isNew = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P
      if (source.isWeb) {
        val bytes = download(source.location)
        if (isNew) return decode(ImageDecoder.createSource(ByteBuffer.wrap(bytes)), shownWidth)
        return decode(shownWidth) { BitmapFactory.decodeByteArray(bytes, 0, bytes.size, it) }
      }
      if (isNew) return decode(ImageDecoder.createSource(File(source.location)), shownWidth)
      return decode(shownWidth) { BitmapFactory.decodeFile(source.location, it) }
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun decode(source: ImageDecoder.Source, shownWidth: (Size) -> Int): Pair<Size, Bitmap> {
      var size = Size(0, 0)
      val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
        size = info.size
        refuseHuge(size)
        // A picture in the memory of the graphics chip cannot be drawn into another picture.
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val widest = maxOf(shownWidth(size), 1)
        if (size.width > widest) {
          decoder.setTargetSize(widest, maxOf(size.height * widest / size.width, 1))
        }
      }
      return size to bitmap
    }

    private fun decode(
      shownWidth: (Size) -> Int, read: (BitmapFactory.Options) -> Bitmap?,
    ): Pair<Size, Bitmap> {
      val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
      read(options)
      if (options.outWidth <= 0) throw IOException("The system does not know this kind of picture")
      val size = Size(options.outWidth, options.outHeight)
      refuseHuge(size)
      options.inJustDecodeBounds = false
      options.inSampleSize = Integer.highestOneBit(maxOf(size.width / maxOf(shownWidth(size), 1), 1))
      return size to (read(options) ?: throw IOException("The picture is broken"))
    }

    private fun refuseHuge(size: Size) {
      if (size.width.toLong() * size.height > MOST_PIXELS) throw IOException("The picture is too large")
    }

    private fun download(address: String): ByteArray {
      val connection = URL(address).openConnection() as HttpURLConnection
      connection.connectTimeout = WEB_TIMEOUT
      connection.readTimeout = WEB_TIMEOUT
      try {
        return connection.inputStream.use { input ->
          val bytes = ByteArrayOutputStream()
          val part = ByteArray(DEFAULT_BUFFER_SIZE)
          while (true) {
            val count = input.read(part)
            if (count < 0) break
            bytes.write(part, 0, count)
            if (bytes.size() > MOST_WEB_BYTES) throw IOException("The picture is too large")
          }
          bytes.toByteArray()
        }
      } finally {
        connection.disconnect()
      }
    }
  }
}
