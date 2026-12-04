# Tiro's rules for the release build's code shrinker. Tauri adds its own in proguard-tauri.pro at build time.

# Rust loads TiroPlugin by name, Tauri calls its commands by reflection and fills NewKey from JSON.
-keep class app.tiro.TiroPlugin { *; }
-keep class app.tiro.NewKey { *; }
-keep class app.tiro.StartCapture { *; }

# TiroPlugin's @TauriPlugin lists the permissions it asks for in @Permission annotations, read at run time.
-keep class app.tauri.annotation.** { *; }
-keepattributes RuntimeVisibleAnnotations,AnnotationDefault
