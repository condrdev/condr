package dev.condr.companion.ui.chat

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The images a Chat shows small, decoded about as large as it draws them and kept for a while. */
object Pictures {
  private const val LONGEST = 480
  private const val LARGE = 2_048
  private const val KEPT_BYTES = 48 * 1024 * 1024

  private val kept =
    object : LruCache<String, ImageBitmap>(KEPT_BYTES) {
      override fun sizeOf(key: String, value: ImageBitmap) = value.asAndroidBitmap().byteCount
    }

  fun known(id: String): ImageBitmap? = kept.get(id)

  /** None for what is no image Android can read. */
  suspend fun decoded(id: String, bytes: ByteArray): ImageBitmap? =
    withContext(Dispatchers.Default) { decode(bytes, LONGEST) }?.also { kept.put(id, it) }

  /** For the whole screen, with something left to come nearer to; not kept. */
  suspend fun large(bytes: ByteArray): ImageBitmap? =
    withContext(Dispatchers.Default) { decode(bytes, LARGE) }

  /** With its longer side between `most` and twice that, or as it is where it is shorter. */
  fun decode(bytes: ByteArray, most: Int): ImageBitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    options.inSampleSize = halvings(maxOf(options.outWidth, options.outHeight), most)
    options.inJustDecodeBounds = false
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
  }
}

/** The power of two that brings `length` near `most` without going under it. */
fun halvings(length: Int, most: Int): Int {
  var sample = 1
  while (length / (sample * 2) >= most) sample *= 2
  return sample
}

/** The longest side of a photo that goes up: what Claude scales to itself (ADR 0115). */
const val LONGEST_PHOTO = 2_000
private const val JPEG_QUALITY = 85

/** `width` by `height` with its longer side at most `most`. */
fun fitted(width: Int, height: Int, most: Int): Pair<Int, Int> {
  val longest = maxOf(width, height)
  if (longest <= most) return width to height
  return maxOf(1, (width.toLong() * most / longest).toInt()) to
    maxOf(1, (height.toLong() * most / longest).toInt())
}

/**
 * A photo as the JPEG that goes up: upright, whatever format it had, and at most [LONGEST_PHOTO]
 * long. None for what is no image.
 */
suspend fun ContentResolver.photo(uri: Uri): ByteArray? =
  withContext(Dispatchers.IO) {
    try {
      val bitmap =
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(this@photo, uri)) { decoder, info, _ ->
          val (width, height) = fitted(info.size.width, info.size.height, LONGEST_PHOTO)
          decoder.setTargetSize(width, height)
          decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
      val opaque = bitmap.onWhite()
      ByteArrayOutputStream().use { out ->
        opaque.compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, out)
        out.toByteArray()
      }
    } catch (_: IOException) {
      null
    } catch (_: SecurityException) {
      null
    }
  }

/** JPEG has no transparency, and would show it black. */
private fun Bitmap.onWhite(): Bitmap {
  if (!hasAlpha()) return this
  val opaque = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
  android.graphics.Canvas(opaque).apply {
    drawColor(android.graphics.Color.WHITE)
    drawBitmap(this@onWhite, 0f, 0f, null)
  }
  return opaque
}
