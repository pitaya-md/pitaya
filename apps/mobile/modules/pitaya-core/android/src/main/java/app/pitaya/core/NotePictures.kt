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
import app.pitaya.core.rust.SvgPicture
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import kotlin.math.ceil

/** How many bytes of pictures stay in memory, which is a few screens. */
private const val MOST_KEPT = 64 * 1024 * 1024

/** Larger pictures take long to read, also when they show small. */
private const val MOST_PIXELS = 120_000_000L
private const val MOST_BYTES = 32 * 1024 * 1024
private const val WEB_TIMEOUT = 15_000
private val WEB = listOf("https://", "http://")
private const val SVG = "image/svg+xml"

internal sealed interface PictureKey {
  /** What the source calls it. */
  data class Named(val name: String) : PictureKey

  /** The text of its block. */
  data class Drawing(val source: String) : PictureKey

  data class Diagram(val picture: SvgPicture) : PictureKey {
    val size = sizeOf(picture)
  }
}

private fun sizeOf(picture: SvgPicture) = Size(ceil(picture.width()).toInt(), ceil(picture.height()).toInt())

/** The pictures and drawings of the open note. They load when they come near the screen. */
internal class NotePictures(private val listener: Listener) {
  interface Listener {
    /** The one who hears this answers with [NotePictures.locate]. */
    fun onPictureWanted(name: String)

    /** The size of a picture is known now, or that it cannot show. */
    fun onPictureRead(key: PictureKey)

    fun onPictureReady()
  }

  private class Picture(val source: Source, val size: Size?) {
    /** More pixels than this do not exist, or take too much memory. */
    var mostWidth = Int.MAX_VALUE
  }

  private sealed interface Source {
    class Web(val address: String) : Source

    class Local(val file: File) : Source

    class Drawing(val source: String) : Source

    class Diagram(val picture: SvgPicture) : Source

    data object Missing : Source
  }

  private val pictures = HashMap<PictureKey, Picture>()
  private val loading = HashMap<PictureKey, (Size) -> Int>()
  private val bitmaps = object : LruCache<PictureKey, Bitmap>(MOST_KEPT) {
    override fun sizeOf(key: PictureKey, bitmap: Bitmap) = bitmap.allocationByteCount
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
  fun size(key: PictureKey): Size? = (key as? PictureKey.Diagram)?.size ?: pictures[key]?.size

  fun isBroken(key: PictureKey) = pictures[key]?.let { it.size == null } ?: false

  /** Loads the picture when it is not in memory. `shownWidth` says how wide one of some size shows. */
  fun bitmap(key: PictureKey, shownWidth: (Size) -> Int): Bitmap? {
    val bitmap = bitmaps.get(key)
    val known = pictures[key]
    val size = known?.size
    val isEnough = bitmap != null && size != null && bitmap.width >= minOf(shownWidth(size), known.mostWidth)
    if (isEnough || isBroken(key) || key in loading) return bitmap
    loading[key] = shownWidth
    val source = known?.source ?: when (key) {
      is PictureKey.Drawing -> Source.Drawing(key.source)
      is PictureKey.Diagram -> Source.Diagram(key.picture)
      is PictureKey.Named -> Source.Web(key.name).takeIf { WEB.any(key.name::startsWith) }
    }
    if (source != null) load(key, source, shownWidth) else listener.onPictureWanted((key as PictureKey.Named).name)
    return bitmap
  }

  /** `location` is the path of the file, or `null` when there is none. */
  fun locate(name: String, location: String?) {
    val key = PictureKey.Named(name)
    val shownWidth = loading[key] ?: return
    val known = pictures[key]
    when {
      location != null -> load(key, Source.Local(File(location)), shownWidth)
      known == null -> finish(key, Source.Missing, null)
      else -> loading.remove(key)
    }
  }

  /** Asks again for the pictures that had no file, after the files changed. */
  fun wantMissing() {
    for ((key, picture) in pictures) {
      if (picture.source !is Source.Missing || key !is PictureKey.Named || key in loading) continue
      loading[key] = { it.width }
      listener.onPictureWanted(key.name)
    }
  }

  private fun load(key: PictureKey, source: Source, shownWidth: (Size) -> Int) {
    val asked = generation
    WORKERS.execute {
      val read = try {
        read(source, shownWidth)
      } catch (error: Exception) {
        broken(error)
      } catch (error: OutOfMemoryError) {
        broken(error)
      }
      MAIN.post { if (asked == generation) finish(key, source, read) }
    }
  }

  /** An address, a file or its size can fail in many ways, and none of them may close the app. */
  private fun broken(error: Throwable): Nothing? {
    Log.w("PitayaNote", "A picture cannot show", error)
    return null
  }

  private fun finish(key: PictureKey, source: Source, read: Pair<Size, Bitmap>?) {
    val shownWidth = loading.remove(key)
    val isNew = pictures[key]?.size == null
    val picture = Picture(source, read?.first)
    pictures[key] = picture
    if (read != null) {
      val (size, bitmap) = read
      if (shownWidth != null && bitmap.width < shownWidth(size)) picture.mostWidth = bitmap.width
      bitmaps.put(key, bitmap)
    }
    if (isNew || read == null) listener.onPictureRead(key) else listener.onPictureReady()
  }

  private companion object {
    val MAIN = Handler(Looper.getMainLooper())
    val WORKERS = Executors.newFixedThreadPool(2) { work ->
      Thread(work, "note-pictures").apply {
        isDaemon = true
        priority = Thread.MIN_PRIORITY
      }
    }

    fun read(source: Source, shownWidth: (Size) -> Int): Pair<Size, Bitmap> = when (source) {
      is Source.Web -> {
        val (bytes, type) = download(source.address)
        if (type?.startsWith(SVG) == true) {
          SvgPicture.read(bytes).use { draw(it, shownWidth) }
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
          decode(ImageDecoder.createSource(ByteBuffer.wrap(bytes)), shownWidth)
        } else {
          decode(shownWidth) { BitmapFactory.decodeByteArray(bytes, 0, bytes.size, it) }
        }
      }
      is Source.Local -> if (source.file.extension.equals("svg", ignoreCase = true)) {
        if (source.file.length() > MOST_BYTES) throw IOException("The picture is too large")
        SvgPicture.read(source.file.readBytes()).use { draw(it, shownWidth) }
      } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        decode(ImageDecoder.createSource(source.file), shownWidth)
      } else {
        decode(shownWidth) { BitmapFactory.decodeFile(source.file.path, it) }
      }
      is Source.Drawing -> SvgPicture.drawing(source.source).use { draw(it, shownWidth) }
      is Source.Diagram -> draw(source.picture, shownWidth)
      is Source.Missing -> throw IOException("There is no such picture")
    }

    private fun draw(picture: SvgPicture, shownWidth: (Size) -> Int): Pair<Size, Bitmap> {
      val size = sizeOf(picture)
      val pixels = picture.pixels(shownWidth(size).coerceAtLeast(1).toUInt())
        ?: throw IOException("The picture is too large")
      val bitmap = Bitmap.createBitmap(pixels.width.toInt(), pixels.height.toInt(), Bitmap.Config.ARGB_8888)
      bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels.bytes))
      return size to bitmap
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

    /** With the kind that the server says it is. */
    private fun download(address: String): Pair<ByteArray, String?> {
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
            if (bytes.size() > MOST_BYTES) throw IOException("The picture is too large")
          }
          bytes.toByteArray() to connection.contentType
        }
      } finally {
        connection.disconnect()
      }
    }
  }
}
