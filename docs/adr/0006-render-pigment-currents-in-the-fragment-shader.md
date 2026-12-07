# Render Pigment Currents in the fragment shader

Render Pigment Currents live in the OpenGL 3.3 fragment shader for each
composited background layer so moving pools and the warped gradient share the
artwork's transition. Evaluate each unique canonical unmirrored field undithered
into a reduced-resolution `GL_RGBA16F` offscreen framebuffer (capped at 360 px
height and cached across matching slots and resting frames), then upsample,
mirror, and dither at native physical viewport resolution during compositing.
Use the static one-dimensional gradient lookup table for static Now Playing
Screens, including reduced animation, Static Fixture Mode, and the fallback
without usable artwork. Live rendering keeps the GPU working at the
display-paced cadence while Playing or Starting with usable artwork, and the
Renderer stops requesting continuous background frames once Paused settles,
holding the final shader frame between scheduled wakeups.
