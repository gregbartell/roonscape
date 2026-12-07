# Use Qt Quick for native compositing

Superseded by [ADR-0007](0007-use-qwindow-and-opengl-for-native-compositing.md).

The Renderer originally used Qt Quick/OpenGL for windowing and layered
compositing, with Rust presentation logic and Pango text shaping. Text and
artwork textures were prepared off the presentation loop and uploaded through a
shared graphics context so animation continued during content preparation. This
design accepted a C++ boundary and Qt runtime dependencies; GTK supplies the
platform animation preference.
