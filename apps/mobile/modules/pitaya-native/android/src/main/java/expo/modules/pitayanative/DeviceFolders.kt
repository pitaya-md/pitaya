package expo.modules.pitayanative

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.DocumentsContract
import android.provider.Settings
import androidx.core.content.ContextCompat
import java.io.File

/** Folders that the person picked, as places on the disk of the device. */
object DeviceFolders {
  private const val DISKS = "com.android.externalstorage.documents"
  private const val DOWNLOADS = "com.android.providers.downloads.documents"
  private const val RAW = "raw:"

  /** `null` for a folder that is not on the device, such as one of Google Drive. */
  fun path(context: Context, uri: Uri): String? {
    val id = try {
      DocumentsContract.getTreeDocumentId(uri)
    } catch (error: IllegalArgumentException) {
      return null
    }
    return when (uri.authority) {
      DISKS -> pathOnDisk(context, id.substringBefore(':'), id.substringAfter(':', ""))
      DOWNLOADS -> when {
        id == "downloads" -> downloads().path
        id.startsWith(RAW) -> id.removePrefix(RAW)
        else -> null
      }
      else -> null
    }
  }

  fun isAllowed(context: Context): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      Environment.isExternalStorageManager()
    } else {
      val permission = Manifest.permission.WRITE_EXTERNAL_STORAGE
      ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED
    }

  /** Android 11 and later give this access only in their settings. */
  fun openSettings(context: Context) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
    val app = Uri.fromParts("package", context.packageName, null)
    try {
      context.startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, app))
    } catch (error: ActivityNotFoundException) {
      context.startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
    }
  }

  private fun pathOnDisk(context: Context, disk: String, path: String): String? {
    val root = when (disk) {
      "primary" -> Environment.getExternalStorageDirectory()
      "home" -> Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS)
      else -> card(context, disk)
    }
    return root?.let { if (path.isEmpty()) it.path else File(it, path).path }
  }

  private fun card(context: Context, id: String): File? {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return File("/storage", id).takeIf(File::exists)
    val disks = context.getSystemService(StorageManager::class.java).storageVolumes
    return disks.find { it.uuid.equals(id, ignoreCase = true) }?.directory ?: File("/storage", id)
  }

  private fun downloads(): File =
    Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
}
