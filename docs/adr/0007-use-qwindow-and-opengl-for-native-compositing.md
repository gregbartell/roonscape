# Use QWindow and OpenGL for native compositing

Supersedes [ADR-0005](0005-use-qt-quick-for-native-compositing.md).

The Renderer uses a bare OpenGL `QWindow` driven by a dedicated render thread
owning its `QOpenGLContext`, with Rust presentation logic and Pango text
shaping. Direct swapchain control eliminates Qt Quick/QRhi's unconditional
full-frame color clear, drops the `Qt6Quick`/`qt6-declarative` runtime and
build dependency, and removes the extra global share context so only the render
context and the shared upload worker context remain. GTK continues to supply
the platform animation preference.
