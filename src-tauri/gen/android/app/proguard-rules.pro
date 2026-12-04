# Tiro's rules for the release build's code shrinker. Tauri adds its own in proguard-tauri.pro at build time.

# Rust loads TiroPlugin by name, Tauri calls its commands by reflection and fills NewKey from JSON.
-keep class app.tiro.TiroPlugin { *; }
-keep class app.tiro.NewKey { *; }
