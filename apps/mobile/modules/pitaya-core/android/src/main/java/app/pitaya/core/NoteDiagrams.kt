package app.pitaya.core

import android.os.Handler
import android.os.Looper
import android.util.Log
import app.pitaya.core.rust.NoteLook
import app.pitaya.core.rust.SvgPicture
import java.util.concurrent.Executors

/** Draws the Mermaid diagrams near the screen, one at a time and away from the thread of the view. */
internal class NoteDiagrams(private val onDrawn: (source: String, picture: SvgPicture?) -> Unit) {
  private var wanted = emptyList<String>()
  private var isDrawing = false

  /** What was asked for another note or look has another number. */
  private var generation = 0

  fun clear() {
    generation++
    wanted = emptyList()
    isDrawing = false
  }

  /** What is no longer near the screen when its turn comes is not drawn. */
  fun want(sources: List<String>, look: NoteLook) {
    wanted = sources
    drawNext(look)
  }

  private fun drawNext(look: NoteLook) {
    val source = wanted.firstOrNull() ?: return
    if (isDrawing) return
    isDrawing = true
    val asked = generation
    WORKER.execute {
      val picture = try {
        look.drawDiagram(source)
      } catch (error: Exception) {
        Log.w("PitayaNote", "A diagram cannot show", error)
        null
      }
      MAIN.post {
        if (asked == generation) {
          isDrawing = false
          wanted = wanted - source
          onDrawn(source, picture)
          drawNext(look)
        }
        picture?.destroy()
      }
    }
  }

  private companion object {
    val MAIN = Handler(Looper.getMainLooper())
    val WORKER = Executors.newSingleThreadExecutor { work ->
      Thread(work, "note-diagrams").apply {
        isDaemon = true
        priority = Thread.MIN_PRIORITY
      }
    }
  }
}
