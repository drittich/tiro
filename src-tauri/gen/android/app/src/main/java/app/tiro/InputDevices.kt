package app.tiro

import android.media.AudioDeviceInfo
import android.media.AudioManager

/**
 * The headset mics that can record the Room Track instead of the phone's own microphones: wired, Bluetooth (SCO or
 * LE audio) and USB. The phone's built-in mics are the default and aren't listed. Each is known by a key, its kind
 * and product name (`bluetooth:Jabra Evolve2`), because Android gives a device a new ID each time it reconnects.
 */
object InputDevices {
  /** A listed mic, as Settings shows it and saves it. */
  data class Choice(val key: String, val name: String, val device: AudioDeviceInfo)

  fun list(audio: AudioManager): List<Choice> =
    audio.getDevices(AudioManager.GET_DEVICES_INPUTS)
      .mapNotNull { device -> kind(device.type)?.let { Choice(key(it, name(device)), name(device), device) } }
      // A headset connected over both SCO and LE audio is listed once; LE audio is preferred.
      .sortedBy { if (it.device.type == AudioDeviceInfo.TYPE_BLE_HEADSET) 0 else 1 }
      .distinctBy { it.key }

  /** The connected mic saved as `key`, or null when it isn't connected. */
  fun find(audio: AudioManager, key: String): Choice? = list(audio).firstOrNull { it.key == key }

  /** Bluetooth mics only reach `AudioRecord` while they are the communication device (Android 12 and later). */
  fun isBluetooth(device: AudioDeviceInfo) =
    device.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO || device.type == AudioDeviceInfo.TYPE_BLE_HEADSET

  /** The output half of a Bluetooth headset mic, which `setCommunicationDevice` takes. */
  fun communicationDevice(audio: AudioManager, mic: AudioDeviceInfo): AudioDeviceInfo? {
    val candidates = audio.availableCommunicationDevices.filter { it.type == mic.type }
    return candidates.firstOrNull { it.productName?.toString() == mic.productName?.toString() } ?: candidates.firstOrNull()
  }

  private fun key(kind: String, name: String) = "$kind:$name"

  private fun kind(type: Int): String? = when (type) {
    AudioDeviceInfo.TYPE_WIRED_HEADSET -> "wired"
    AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET -> "bluetooth"
    AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_ACCESSORY -> "usb"
    else -> null
  }

  private fun name(device: AudioDeviceInfo): String {
    val product = device.productName?.toString()?.trim().orEmpty()
    // A wired headset's product name is often the phone's own model, which says nothing about the mic.
    if (product.isNotEmpty() && product != android.os.Build.MODEL) return product
    return when (kind(device.type)) {
      "wired" -> "Wired headset"
      "bluetooth" -> "Bluetooth headset"
      else -> "USB microphone"
    }
  }
}
