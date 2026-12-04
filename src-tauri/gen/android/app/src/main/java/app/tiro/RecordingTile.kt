package app.tiro

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.util.Log

/**
 * Tiro's Quick Settings tile: active while a Meeting records. Tapping it then stops the Meeting, as the
 * notification's Stop does. Tapping it otherwise opens Tiro with [ACTION_START] through [ALIAS], because Android
 * lets only a visible app start a microphone service, and a tile is not on the list of exceptions; [TiroPlugin]
 * passes the tap to the UI, which starts the Meeting as its Start button does (asking for any permission it lacks)
 * and then sends Tiro back to the background.
 */
class RecordingTile : TileService() {
  companion object {
    const val ACTION_START = "app.tiro.action.START_MEETING_FROM_TILE"

    /**
     * The non-exported `<activity-alias>` of [MainActivity] the tile opens Tiro through. MainActivity is exported,
     * as the launcher needs, so any app could send it [ACTION_START]; only Tiro can launch this alias.
     */
    const val ALIAS = "app.tiro.TileStart"

    /** Whether `intent` is a tile tap asking to start a Meeting: [ACTION_START], arriving through [ALIAS]. */
    fun isStart(intent: Intent): Boolean =
      intent.action == ACTION_START && intent.component?.className == ALIAS

    /** Asks the system to show the tile's state again, for a change made while the shade is open. */
    fun refresh(context: Context) {
      try {
        requestListeningState(context, ComponentName(context, RecordingTile::class.java))
      } catch (e: Exception) {
        Log.w("Tiro", "could not refresh the Quick Settings tile: $e")
      }
    }
  }

  override fun onStartListening() {
    show(RecordingService.isRecording)
  }

  override fun onClick() {
    if (RecordingService.isRecording) {
      // The audio ends, and Rust stops the Meeting as for the notification's Stop.
      RecordingService.stop()
      show(false)
      return
    }
    val open = PendingIntent.getActivity(
      this,
      0,
      Intent().setClassName(this, ALIAS).setAction(ACTION_START).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    )
    if (isLocked) {
      unlockAndRun { startActivityAndCollapse(open) }
    } else {
      startActivityAndCollapse(open)
    }
  }

  private fun show(recording: Boolean) {
    val tile = qsTile ?: return
    tile.state = if (recording) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
    tile.subtitle = if (recording) "Recording" else "Start a Meeting"
    tile.updateTile()
  }
}
