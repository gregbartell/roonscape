#include "window.h"
#include "buffer_age.h"
#include "shaders.h"
#include <QExposeEvent>
#include <QFile>
#include <QGuiApplication>
#include <QIcon>
#include <QImageReader>
#include <QKeyEvent>
#include <QOffscreenSurface>
#include <QOpenGLContext>
#include <QOpenGLExtraFunctions>
#include <QOpenGLShaderProgram>
#include <QPlatformSurfaceEvent>
#include <QResizeEvent>
#include <QScreen>
#include <QSocketNotifier>
#include <QSurfaceFormat>
#include <QThread>
#include <QTimer>
#include <QWindow>
#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdio>
#include <cstring>
#include <ctime>
#include <deque>
#include <functional>
#include <future>
#include <jpeglib.h>
#include <memory>
#include <mutex>
#include <setjmp.h>
#include <thread>
#include <vector>

namespace {
using Gl = QOpenGLExtraFunctions;
using roonscape::BufferAgeTracker;
using roonscape::InnerArtKey;
using roonscape::PixelRect;
using roonscape::spritesOverlapInnerRect;
std::atomic<uint64_t> frameSerial{0};
std::atomic<int64_t> frameTime{0};
std::atomic<uint64_t> nextTextureGeneration{0};
thread_local uint64_t submissionFrame = 0, submissionScene = 0;

bool hasSpaceDelimitedToken(const char *extensions, const char *token) {
    if (!extensions || !token || !*token) return false;
    const size_t len = std::strlen(token);
    const char *p = extensions;
    while (*p) {
        while (*p == ' ') ++p;
        if (!*p) break;
        const char *start = p;
        while (*p && *p != ' ') ++p;
        if (size_t(p - start) == len && std::memcmp(start, token, len) == 0) return true;
    }
    return false;
}

struct TextureFormat { GLint internal; GLenum format, type; size_t bytes; };
TextureFormat textureFormat(uint32_t format) {
    switch (format) {
    case 0: return {GL_RGBA8, GL_RGBA, GL_UNSIGNED_BYTE, 4};
    case 1: return {GL_RGBA8, GL_BGRA, GL_UNSIGNED_BYTE, 4};
    case 2: return {GL_R8, GL_RED, GL_UNSIGNED_BYTE, 1};
    case 3: return {GL_RGBA32I, GL_RGBA_INTEGER, GL_INT, 16};
    case 4: return {GL_RGB16I, GL_RGB_INTEGER, GL_SHORT, 6};
    case 5: return {GL_RGBA8, GL_RGBA, GL_UNSIGNED_BYTE, 4};
    default: throw std::runtime_error("Unsupported texture format");
    }
}

size_t textureStorageBytes(uint32_t width, uint32_t height, uint32_t format) {
    return size_t(width) * height * textureFormat(format).bytes;
}

struct UploadedTexture { GLuint id; GLsync ready; };

class UploadWorker {
    struct Allocation { GLuint id; uint32_t width, height, format; };
    struct FenceEntry { uint64_t epoch; GLsync sync; };
    std::unique_ptr<QOffscreenSurface> surface;
    std::thread thread;
    std::mutex mutex;
    std::condition_variable changed;
    std::deque<std::function<void(Gl *)>> requests;
    std::vector<Allocation> retired;
    size_t retiredBytes = 0;
    bool stopping = false;
    GLint textureLimit = 0;
    std::mutex fenceMutex;
    std::deque<FenceEntry> fenceRing;
    uint64_t signaledEpoch = 0;
    static constexpr size_t poolLimit = 4 * 1024 * 1024;
    static constexpr size_t maxPooledTextureBytes = 1024 * 1024;
public:
    explicit UploadWorker(QOpenGLContext *share) : surface(new QOffscreenSurface) {
        if (!share) throw std::runtime_error("No shared OpenGL context");
        surface->setFormat(share->format());
        surface->create();
        if (!surface->isValid()) throw std::runtime_error("Cannot create upload surface");
        std::promise<bool> ready;
        auto initialized = ready.get_future();
        thread = std::thread([this, share, &ready] {
            QOpenGLContext context;
            context.setFormat(share->format());
            context.setShareContext(share);
            const bool valid = context.create() && context.makeCurrent(surface.get());
            if (valid) context.extraFunctions()->glGetIntegerv(GL_MAX_TEXTURE_SIZE, &textureLimit);
            ready.set_value(valid);
            if (!valid) return;
            auto *gl = context.extraFunctions();
            for (;;) {
                std::function<void(Gl *)> request;
                {
                    std::unique_lock lock(mutex);
                    changed.wait(lock, [this] { return stopping || !requests.empty(); });
                    if (requests.empty() && stopping) break;
                    request = std::move(requests.front());
                    requests.pop_front();
                }
                request(gl);
            }
            gl->glFinish();
            {
                std::lock_guard lock(fenceMutex);
                for (const auto &entry : fenceRing) gl->glDeleteSync(entry.sync);
                fenceRing.clear();
            }
            for (auto &allocation : retired) gl->glDeleteTextures(1, &allocation.id);
            context.doneCurrent();
        });
        if (!initialized.get()) {
            thread.join();
            throw std::runtime_error("Cannot initialize upload context");
        }
    }
    ~UploadWorker() {
        { std::lock_guard lock(mutex); stopping = true; }
        changed.notify_one();
        thread.join();
    }
    uint32_t maximumTextureSize() const { return uint32_t(textureLimit); }
    void enqueue(std::function<void(Gl *)> request) {
        { std::lock_guard lock(mutex); requests.push_back(std::move(request)); }
        changed.notify_one();
    }
    std::future<UploadedTexture> upload(uint32_t width, uint32_t height, uint32_t format, const void *pixels) {
        auto ready = std::make_shared<std::promise<UploadedTexture>>();
        auto result = ready->get_future();
        enqueue([this, width, height, format, pixels, ready](Gl *gl) {
            const auto spec = textureFormat(format);
            // Expand opaque input before entering the driver. The upload
            // worker overlaps this conversion with palette sampling.
            QImage expanded;
            const void *uploadPixels = pixels;
            if (format == 5) {
                const QImage source(static_cast<const uint8_t *>(pixels),int(width),int(height),
                                    int((width*3+3)&~3u),QImage::Format_RGB888);
                expanded=source.convertToFormat(QImage::Format_RGBA8888);
                if (expanded.isNull()) { ready->set_value({0,nullptr}); return; }
                uploadPixels=expanded.constBits();
            }
            GLuint id = 0;
            auto found = std::find_if(retired.begin(), retired.end(), [=](const auto &a) {
                return a.width == width && a.height == height && a.format == format;
            });
            if (found != retired.end()) {
                id = found->id;
                retiredBytes -= textureStorageBytes(width, height, format);
                retired.erase(found);
            }
            const bool reused = id != 0;
            if (!id) gl->glGenTextures(1, &id);
            gl->glBindTexture(GL_TEXTURE_2D, id);
            const GLint filter = (format == 3 || format == 4) ? GL_NEAREST : GL_LINEAR;
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filter);
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, filter);
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            gl->glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
            if (reused) gl->glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, width, height, spec.format, spec.type, uploadPixels);
            else gl->glTexImage2D(GL_TEXTURE_2D, 0, spec.internal, width, height, 0, spec.format, spec.type, uploadPixels);
            if (gl->glGetError() != GL_NO_ERROR) {
                gl->glDeleteTextures(1,&id); ready->set_value({0,nullptr}); return;
            }
            // Flush upload context so the fence is visible to glWaitSync on the render context.
            GLsync sync = gl->glFenceSync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);
            if (!sync) { gl->glDeleteTextures(1,&id); ready->set_value({0,nullptr}); return; }
            gl->glFlush();
            ready->set_value({id,sync});
        });
        return result;
    }
    void recordPaintFence(Gl *gl, uint64_t epoch) {
        GLsync sync = gl->glFenceSync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);
        if (!sync) throw std::runtime_error("Cannot fence rendered textures");
        // No mid-frame glFlush(): swapBuffers() flushes the stream while current
        // still retains every texture referenced by this frame.
        std::lock_guard lock(fenceMutex);
        fenceRing.push_back({epoch, sync});
    }
    void retirePaintFences(Gl *gl) {
        for (;;) {
            FenceEntry front{};
            {
                std::lock_guard lock(fenceMutex);
                if (fenceRing.empty()) return;
                front = fenceRing.front();
            }
            const GLenum status = gl->glClientWaitSync(front.sync, 0, 0);
            if (status != GL_ALREADY_SIGNALED && status != GL_CONDITION_SATISFIED) return;
            {
                std::lock_guard lock(fenceMutex);
                if (!fenceRing.empty() && fenceRing.front().epoch == front.epoch) {
                    fenceRing.pop_front();
                    if (front.epoch > signaledEpoch) signaledEpoch = front.epoch;
                }
            }
            gl->glDeleteSync(front.sync);
        }
    }
    void clearPaintFences(Gl *gl) {
        std::deque<FenceEntry> remaining;
        {
            std::lock_guard lock(fenceMutex);
            if (!fenceRing.empty() && fenceRing.back().epoch > signaledEpoch)
                signaledEpoch = fenceRing.back().epoch;
            remaining.swap(fenceRing);
        }
        if (gl) {
            for (const auto &entry : remaining) gl->glDeleteSync(entry.sync);
        }
    }
    void release(GLuint id, uint32_t width, uint32_t height, uint32_t format,
                 uint64_t lastUseEpoch, GLsync ready) {
        enqueue([this, id, width, height, format, lastUseEpoch, ready](Gl *gl) {
            if (lastUseEpoch > 0) {
                std::lock_guard lock(fenceMutex);
                if (lastUseEpoch > signaledEpoch) {
                    for (const auto &entry : fenceRing) {
                        if (entry.epoch >= lastUseEpoch) {
                            gl->glWaitSync(entry.sync, 0, GL_TIMEOUT_IGNORED);
                            break;
                        }
                    }
                }
            }
            if (ready) {
                gl->glWaitSync(ready, 0, GL_TIMEOUT_IGNORED);
                gl->glDeleteSync(ready);
            }
            const size_t bytes = textureStorageBytes(width, height, format);
            if (bytes <= maxPooledTextureBytes && retiredBytes + bytes <= poolLimit) {
                retired.push_back({id, width, height, format});
                retiredBytes += bytes;
            } else {
                gl->glDeleteTextures(1, &id);
            }
        });
    }
};

struct Texture {
    GLuint id = 0;
    uint32_t width = 0, height = 0, format = 0;
    uint64_t generation = 0;
    std::shared_ptr<UploadWorker> worker;
    GLsync ready = nullptr;
    std::atomic<uint64_t> lastUseEpoch{0};
    ~Texture() {
        worker->release(id,width,height,format,lastUseEpoch.load(std::memory_order_acquire),ready);
    }
};

static void zeroRgbRowPadding(QImage &pixels) {
    const int used = pixels.width() * 3;
    const int stride = pixels.bytesPerLine();
    if (stride > used) {
        auto *base = pixels.bits();
        for (int y = 0; y < pixels.height(); ++y) {
            std::memset(base + y * stride + used, 0, size_t(stride - used));
        }
    }
}

struct JpegError { jpeg_error_mgr base; jmp_buf jump; };
static bool probeJpegDecodeSize(
    const QByteArray &bytes,
    QSize size,
    uint32_t maxDim,
    QSize &outputSize,
    unsigned &scaleNum
) {
    jpeg_decompress_struct decoder{};
    JpegError error{};
    decoder.err = jpeg_std_error(&error.base);
    error.base.error_exit = [](j_common_ptr common) {
        longjmp(reinterpret_cast<JpegError *>(common->err)->jump, 1);
    };
    if (setjmp(error.jump)) {
        jpeg_destroy_decompress(&decoder);
        return false;
    }
    jpeg_create_decompress(&decoder);
    jpeg_mem_src(&decoder, reinterpret_cast<const unsigned char *>(bytes.constData()), bytes.size());
    if (jpeg_read_header(&decoder, TRUE) != JPEG_HEADER_OK
        || decoder.image_width != unsigned(size.width()) || decoder.image_height != unsigned(size.height())
        || (decoder.jpeg_color_space != JCS_YCbCr && decoder.jpeg_color_space != JCS_RGB
            && decoder.jpeg_color_space != JCS_GRAYSCALE)) {
        jpeg_destroy_decompress(&decoder);
        return false;
    }
    scaleNum = 8;
    if (maxDim > 0 && std::max(decoder.image_width, decoder.image_height) > maxDim) {
        for (unsigned num = 1; num <= 8; ++num) {
            decoder.scale_num = num;
            decoder.scale_denom = 8;
            jpeg_calc_output_dimensions(&decoder);
            if (std::max(decoder.output_width, decoder.output_height) >= maxDim) {
                scaleNum = num;
                break;
            }
        }
    }
    decoder.scale_num = scaleNum;
    decoder.scale_denom = 8;
    decoder.out_color_space = JCS_RGB;
    jpeg_calc_output_dimensions(&decoder);
    outputSize = QSize(int(decoder.output_width), int(decoder.output_height));
    jpeg_destroy_decompress(&decoder);
    return outputSize.width() > 0 && outputSize.height() > 0;
}

bool decodeJpeg(const QByteArray &bytes, QSize size, uint32_t maxDim, QImage &pixels) {
    // Allocate C++ objects before the libjpeg error jump. Its error path only
    // crosses C operations; no object requiring destruction is bypassed.
    QSize outputSize = size;
    unsigned scaleNum = 8;
    if (maxDim > 0 && std::max(size.width(), size.height()) > int(maxDim)) {
        if (!probeJpegDecodeSize(bytes, size, maxDim, outputSize, scaleNum)) return false;
    }
    if (pixels.size() != outputSize || pixels.format() != QImage::Format_RGB888)
        pixels = QImage(outputSize, QImage::Format_RGB888);
    if (pixels.isNull()) return false;
    auto *base = pixels.bits();
    const int stride = pixels.bytesPerLine();
    zeroRgbRowPadding(pixels);
    jpeg_decompress_struct decoder{};
    JpegError error{};
    decoder.err = jpeg_std_error(&error.base);
    error.base.error_exit = [](j_common_ptr common) {
        longjmp(reinterpret_cast<JpegError *>(common->err)->jump, 1);
    };
    if (setjmp(error.jump)) { jpeg_destroy_decompress(&decoder); return false; }
    jpeg_create_decompress(&decoder);
    jpeg_mem_src(&decoder, reinterpret_cast<const unsigned char *>(bytes.constData()), bytes.size());
    if (jpeg_read_header(&decoder, TRUE) != JPEG_HEADER_OK
        || decoder.image_width != unsigned(size.width()) || decoder.image_height != unsigned(size.height())
        || (decoder.jpeg_color_space != JCS_YCbCr && decoder.jpeg_color_space != JCS_RGB
            && decoder.jpeg_color_space != JCS_GRAYSCALE)) {
        jpeg_destroy_decompress(&decoder);
        return false;
    }
    if (scaleNum < 8) {
        decoder.scale_num = scaleNum;
        decoder.scale_denom = 8;
    }
    decoder.out_color_space = JCS_RGB;
    jpeg_start_decompress(&decoder);
    if (decoder.output_width != unsigned(outputSize.width())
        || decoder.output_height != unsigned(outputSize.height())) {
        jpeg_destroy_decompress(&decoder);
        return false;
    }
    while (decoder.output_scanline < decoder.output_height) {
        JSAMPROW rows[16];
        const unsigned count = std::min(16u, decoder.output_height - decoder.output_scanline);
        for (unsigned row = 0; row < count; ++row) rows[row] = base + (decoder.output_scanline + row) * stride;
        jpeg_read_scanlines(&decoder, rows, count);
    }
    jpeg_finish_decompress(&decoder);
    jpeg_destroy_decompress(&decoder);
    return true;
}

QVector4D vector(RsRect r) { return {r.x,r.y,r.width,r.height}; }

PixelRect unionPixelRect(const PixelRect &a, const PixelRect &b) {
    if (a.empty()) return b;
    if (b.empty()) return a;
    return {
        std::min(a.x0, b.x0),
        std::min(a.y0, b.y0),
        std::max(a.x1, b.x1),
        std::max(a.y1, b.y1),
    };
}

PixelRect intersectPixelRect(const PixelRect &a, const PixelRect &b) {
    if (a.empty() || b.empty()) return {};
    PixelRect r{
        std::max(a.x0, b.x0),
        std::max(a.y0, b.y0),
        std::min(a.x1, b.x1),
        std::min(a.y1, b.y1),
    };
    return r.empty() ? PixelRect{} : r;
}

struct SlotRegions {
    PixelRect halo{};
    PixelRect inner{};
    float insideX = 0.0f, insideY = 0.0f, insideW = 0.0f, insideH = 0.0f;
};

SlotRegions computeSlotRegions(const RsGraphic &g, bool opaqueArtwork, QSize renderSize, QSize physical) {
    SlotRegions out{};
    out.insideX = g.artwork_bounds.x + g.border_width;
    out.insideY = g.artwork_bounds.y + g.border_width;
    out.insideW = g.artwork_bounds.width - 2.0f * g.border_width;
    out.insideH = g.artwork_bounds.height - 2.0f * g.border_width;
    const bool hasDecorations = g.weight > 0.0f && g.artwork_bounds.width > 0.0f
        && g.artwork_bounds.height > 0.0f && g.artwork_opacity > 0.0f;
    if (!hasDecorations) return out;
    const double sx = double(physical.width()) / double(renderSize.width());
    const double sy = double(physical.height()) / double(renderSize.height());
    double hx0_l = double(g.artwork_bounds.x) - 0.5;
    double hy0_l = double(g.artwork_bounds.y) - 0.5;
    double hx1_l = double(g.artwork_bounds.x) + double(g.artwork_bounds.width) + 0.5;
    double hy1_l = double(g.artwork_bounds.y) + double(g.artwork_bounds.height) + 0.5;
    if (out.insideW > 0.0f && out.insideH > 0.0f) {
        hx0_l = std::min(hx0_l, double(out.insideX) - 0.5);
        hy0_l = std::min(hy0_l, double(out.insideY) - 0.5);
        hx1_l = std::max(hx1_l, double(out.insideX) + double(out.insideW) + 0.5);
        hy1_l = std::max(hy1_l, double(out.insideY) + double(out.insideH) + 0.5);
    }
    if (g.shadow_alpha > 0.0f) {
        const double sigma = std::max(double(g.shadow_radius) * 0.5, 0.01);
        const double pad = 6.0 * sigma;
        hx0_l = std::min(hx0_l, double(g.artwork_bounds.x) - pad);
        hy0_l = std::min(hy0_l, double(g.artwork_bounds.y) + double(g.shadow_y) - pad);
        hx1_l = std::max(hx1_l, double(g.artwork_bounds.x) + double(g.artwork_bounds.width) + pad);
        hy1_l = std::max(hy1_l, double(g.artwork_bounds.y) + double(g.shadow_y) + double(g.artwork_bounds.height) + pad);
    }
    if (g.plate_bounds.width > 0.0f && g.plate_bounds.height > 0.0f && g.plate.alpha > 0.0f) {
        hx0_l = std::min(hx0_l, double(g.plate_bounds.x) - 0.5);
        hy0_l = std::min(hy0_l, double(g.plate_bounds.y) - 0.5);
        hx1_l = std::max(hx1_l, double(g.plate_bounds.x) + double(g.plate_bounds.width) + 0.5);
        hy1_l = std::max(hy1_l, double(g.plate_bounds.y) + double(g.plate_bounds.height) + 0.5);
    }
    out.halo = {
        std::clamp(int(std::floor(hx0_l * sx - 0.5 - 1e-3)), 0, physical.width()),
        std::clamp(int(std::floor(hy0_l * sy - 0.5 - 1e-3)), 0, physical.height()),
        std::clamp(int(std::ceil(hx1_l * sx - 0.5 + 1e-3)) + 1, 0, physical.width()),
        std::clamp(int(std::ceil(hy1_l * sy - 0.5 + 1e-3)) + 1, 0, physical.height()),
    };
    if (opaqueArtwork && g.artwork_opacity == 1.0f
        && out.insideW > 0.0f && out.insideH > 0.0f && !out.halo.empty()) {
        out.inner = {
            std::clamp(int(std::ceil((double(out.insideX) + 0.5) * sx - 0.5 + 1e-3)), out.halo.x0, out.halo.x1),
            std::clamp(int(std::ceil((double(out.insideY) + 0.5) * sy - 0.5 + 1e-3)), out.halo.y0, out.halo.y1),
            std::clamp(int(std::floor((double(out.insideX) + double(out.insideW) - 0.5) * sx - 0.5 - 1e-3)) + 1, out.halo.x0, out.halo.x1),
            std::clamp(int(std::floor((double(out.insideY) + double(out.insideH) - 0.5) * sy - 0.5 - 1e-3)) + 1, out.halo.y0, out.halo.y1),
        };
    }
    return out;
}

struct CanonicalPigmentKey {
    int width;
    int height;
    float aspect;
    float pool_motion[6][4];
    float pool_color_radius[6][4];
    float palette[3][3];
    float flow_broad[4];
    float flow_detail[4];
    float rail_bounds[2];
    float rail_luminance;
    float live;
    bool light_palette;
    bool dark_palette_only;
};

CanonicalPigmentKey canonicalPigmentKey(int width, int height, float aspect, const RsPigmentCurrents &frame) {
    CanonicalPigmentKey key;
    std::memset(&key, 0, sizeof(key));
    key.width = width;
    key.height = height;
    key.aspect = aspect;
    std::memcpy(key.pool_motion, frame.pool_motion, sizeof(key.pool_motion));
    std::memcpy(key.pool_color_radius, frame.pool_color_radius, sizeof(key.pool_color_radius));
    std::memcpy(key.palette, frame.palette, sizeof(key.palette));
    std::memcpy(key.flow_broad, frame.flow_broad, sizeof(key.flow_broad));
    std::memcpy(key.flow_detail, frame.flow_detail, sizeof(key.flow_detail));
    std::memcpy(key.rail_bounds, frame.rail_bounds, sizeof(key.rail_bounds));
    key.rail_luminance = frame.rail_luminance;
    key.live = frame.live;
    key.light_palette = frame.light_palette;
    key.dark_palette_only = frame.dark_palette_only;
    return key;
}

bool pigmentKeysEqual(const CanonicalPigmentKey &a, const CanonicalPigmentKey &b) {
    return std::memcmp(&a, &b, sizeof(CanonicalPigmentKey)) == 0;
}

struct PigmentFbo {
    GLuint fbo = 0;
    GLuint texture = 0;
    int width = 0;
    int height = 0;
    CanonicalPigmentKey key{};
    bool valid = false;
    uint64_t lastUsed = 0;
};

void uniformRect(Gl *gl, GLint loc, RsRect r) {
    if (loc >= 0) gl->glUniform4f(loc, r.x, r.y, r.width, r.height);
}
void uniformColor(Gl *gl, GLint loc, RsColor c) {
    if (loc >= 0) gl->glUniform4f(loc, c.red, c.green, c.blue, c.alpha);
}
void uniformPixelRect(Gl *gl, GLint loc, PixelRect r) {
    if (loc >= 0) gl->glUniform4f(loc, float(r.x0), float(r.y0), float(r.x1), float(r.y1));
}

// 79 * 7 + 1 aligns stops 0.21, 0.57, and 1.00 onto exact texel centers (0, 252, 553).
constexpr int kPaletteLutWidth = 554;

struct PaletteLut {
    GLuint texture = 0;
    float palette[3][3]{};
    bool valid = false;
    uint64_t lastUsed = 0;
};

void buildPaletteLut(const float palette[3][3], std::array<float, kPaletteLutWidth * 4> &out) {
    constexpr double artworkHold = 0.21;
    constexpr double backgroundStop = 0.57;
    for (int i = 0; i < kPaletteLutWidth; ++i) {
        const double along = artworkHold + 0.79 * (double(i) / double(kPaletteLutWidth - 1));
        double r = 0.0, g = 0.0, b = 0.0;
        if (along <= artworkHold) {
            r = palette[0][0]; g = palette[0][1]; b = palette[0][2];
        } else if (along < backgroundStop) {
            const double t = (along - artworkHold) / (backgroundStop - artworkHold);
            r = palette[0][0] + (palette[1][0] - palette[0][0]) * t;
            g = palette[0][1] + (palette[1][1] - palette[0][1]) * t;
            b = palette[0][2] + (palette[1][2] - palette[0][2]) * t;
        } else if (along < 1.0) {
            const double t = (along - backgroundStop) / (1.0 - backgroundStop);
            r = palette[1][0] + (palette[2][0] - palette[1][0]) * t;
            g = palette[1][1] + (palette[2][1] - palette[1][1]) * t;
            b = palette[1][2] + (palette[2][2] - palette[1][2]) * t;
        } else {
            r = palette[2][0]; g = palette[2][1]; b = palette[2][2];
        }
        const double l = std::cbrt(std::max(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b, 0.0));
        const double m = std::cbrt(std::max(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b, 0.0));
        const double s = std::cbrt(std::max(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b, 0.0));
        const double labL = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
        const double labA = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
        const double labB = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
        const size_t base = size_t(i) * 4;
        out[base + 0] = float(labL);
        out[base + 1] = float(labA);
        out[base + 2] = float(labB);
        out[base + 3] = float(std::hypot(labA, labB) * 1.1);
    }
}

struct PigmentLocations {
    GLint fboSize = -1, aspect = -1;
    GLint poolMotion = -1, poolColorRadius = -1;
    GLint flowBroad = -1, flowDetail = -1, railBounds = -1;
    GLint railLuminance = -1, live = -1, lightPalette = -1, darkPaletteOnly = -1;
};

struct ArtworkOnlyLocations {
    GLint viewport = -1, physicalViewport = -1, outerRect = -1;
    GLint inside = -1, weight = -1;
};

struct BackgroundStaticLocations {
    GLint physicalViewport = -1, outerRect = -1, innerRect = -1;
    GLint background = -1, quiet = -1, steps = -1, hasGradient = -1, weight = -1;
};

struct BackgroundAnimatedLocations {
    GLint physicalViewport = -1, outerRect = -1, innerRect = -1;
    GLint pigmentMirrored = -1, weight = -1;
};

struct ArtworkOnly2Locations {
    GLint viewport = -1, physicalViewport = -1, outerRect = -1;
    GLint inside0 = -1, inside1 = -1, weight0 = -1, weight1 = -1;
};

struct BackgroundAnimated2Locations {
    GLint physicalViewport = -1, outerRect = -1, innerRect = -1;
    GLint mirrored0 = -1, mirrored1 = -1, weight0 = -1, weight1 = -1;
};

struct BackgroundMixed2Locations {
    GLint physicalViewport = -1, outerRect = -1, innerRect = -1;
    GLint background0 = -1, background1 = -1;
    GLint quiet0 = -1, quiet1 = -1;
    GLint steps0 = -1, steps1 = -1;
    GLint hasGradient0 = -1, hasGradient1 = -1;
    GLint hasPigment0 = -1, hasPigment1 = -1;
    GLint mirrored0 = -1, mirrored1 = -1;
    GLint weight0 = -1, weight1 = -1;
};

struct GraphicSlotLocations {
    GLint bounds = -1, plateBounds = -1;
    GLint background = -1, border = -1, plate = -1, quiet = -1, muted = -1;
    GLint steps = -1;
    GLint borderWidth = -1, shadowRadius = -1, shadowY = -1, shadowAlpha = -1;
    GLint weight = -1, artworkOpacity = -1;
    GLint hasArtwork = -1, hasGradient = -1;
    GLint hasPigmentCurrents = -1, pigmentMirrored = -1;
};

struct GraphicsProgram {
    std::unique_ptr<QOpenGLShaderProgram> shader;
    GLint viewport = -1, physicalViewport = -1, outerRect = -1, innerRect = -1;
    std::array<GraphicSlotLocations, 3> graphics{};
    void reset() { shader.reset(); }
};

struct SpriteLocations {
    GLint viewport = -1, bounds = -1, uv = -1, clip = -1, tint = -1, secondary = -1;
    GLint radius = -1, angle = -1, fadeTop = -1, fadeTopOrigin = -1, fadeBottom = -1;
    GLint dimming = -1, kind = -1;
};

void setPigmentCurrents(const PigmentLocations &loc, Gl &gl, const RsPigmentCurrents &frame) {
    gl.glUniform4fv(loc.poolMotion, static_cast<GLsizei>(std::size(frame.pool_motion)), frame.pool_motion[0]);
    gl.glUniform4fv(loc.poolColorRadius, static_cast<GLsizei>(std::size(frame.pool_color_radius)), frame.pool_color_radius[0]);
    gl.glUniform4fv(loc.flowBroad, 1, frame.flow_broad);
    gl.glUniform4fv(loc.flowDetail, 1, frame.flow_detail);
    gl.glUniform2fv(loc.railBounds, 1, frame.rail_bounds);
    gl.glUniform1f(loc.railLuminance, frame.rail_luminance);
    gl.glUniform1f(loc.live, frame.live);
    gl.glUniform1i(loc.lightPalette, frame.light_palette ? 1 : 0);
    gl.glUniform1i(loc.darkPaletteOnly, frame.dark_palette_only ? 1 : 0);
}
class Window : public QWindow {
public:
    RsCallbacks callbacks;
    std::function<void()> onExpose;
    std::function<void()> onResize;
    std::function<void()> onSurfaceAboutToBeDestroyed;
    explicit Window(RsCallbacks input) : callbacks(input) {
        setSurfaceType(QSurface::OpenGLSurface);
    }
    static int keyCode(int key) {
        return key==Qt::Key_Escape?100:key==Qt::Key_Left?101:key==Qt::Key_Right?102:0;
    }
    void keyPressEvent(QKeyEvent *event) override {
        if (!event->isAutoRepeat() && callbacks.input && keyCode(event->key())) callbacks.input(callbacks.context,keyCode(event->key()));
    }
    void keyReleaseEvent(QKeyEvent *event) override {
        if (!event->isAutoRepeat() && callbacks.input && keyCode(event->key())) callbacks.input(callbacks.context,keyCode(event->key())+100);
    }
    void focusInEvent(QFocusEvent *event) override {
        QWindow::focusInEvent(event);
        if (callbacks.input) callbacks.input(callbacks.context,10);
    }
    void focusOutEvent(QFocusEvent *event) override {
        QWindow::focusOutEvent(event);
        if (callbacks.input) callbacks.input(callbacks.context,11);
    }
    void exposeEvent(QExposeEvent *event) override {
        QWindow::exposeEvent(event);
        if (onExpose) onExpose();
    }
    void resizeEvent(QResizeEvent *event) override {
        QWindow::resizeEvent(event);
        if (onResize) onResize();
    }
    bool event(QEvent *ev) override {
        if (ev->type() == QEvent::PlatformSurface) {
            auto *surfaceEvent = static_cast<QPlatformSurfaceEvent *>(ev);
            if (surfaceEvent->surfaceEventType() == QPlatformSurfaceEvent::SurfaceAboutToBeDestroyed) {
                if (onSurfaceAboutToBeDestroyed) onSurfaceAboutToBeDestroyed();
            }
        }
        return QWindow::event(ev);
    }
};
class RenderThread : public QThread {
    std::function<void()> body;
public:
    explicit RenderThread(std::function<void()> fn) : body(std::move(fn)) {}
    void run() override { body(); }
};
struct Scene {
    uint64_t serial = 0;
    bool notifyPainted = true;
    std::vector<RsGraphic> graphics;
    std::vector<RsSprite> sprites;
    std::vector<std::shared_ptr<Texture>> textures;
    std::vector<std::array<GLuint,3>> graphicTextures;
    std::vector<uint64_t> artworkGenerations;
    std::vector<bool> opaqueArtwork;
    std::vector<std::array<GLuint,2>> spriteTextures;
};
}

struct RsTexture { std::shared_ptr<Texture> texture; };
struct RsUpload {
    std::shared_ptr<UploadWorker> worker;
    std::future<UploadedTexture> ready;
    uint32_t width, height, format;
};
struct RsWindow {
    int argc = 1;
    char name[22] = "io.roonscape.Renderer";
    char *argv[2] = {name,nullptr};
    std::unique_ptr<QGuiApplication> application;
    std::unique_ptr<Window> window;
    std::unique_ptr<QOpenGLContext> renderContext;
    std::unique_ptr<RenderThread> renderThread;
    QTimer *renderWake = nullptr;
    std::shared_ptr<UploadWorker> worker;
    std::shared_ptr<Scene> current, spareScene;
    std::shared_ptr<Scene> guiPendingScene;
    bool guiCapturePending = false;
    bool guiUpdateScheduled = false;
    bool inGuiUpdate = false;
    std::mutex renderMutex;
    std::condition_variable renderCond;
    std::condition_variable teardownCond;
    std::shared_ptr<Scene> sharedPendingScene;
    QSize sharedSize;
    double sharedScale = 1.0;
    uint32_t sharedRate = 60000;
    bool sharedExposed = false;
    bool sharedFrameRequested = false;
    bool sharedAnimationActive = false;
    bool sharedCapturePending = false;
    bool sharedSurfaceInvalidated = false;
    bool sharedSurfaceTeardown = false;
    bool sharedSurfaceTeardownAck = false;
    bool sharedStopping = false;
    bool sharedRenderExited = false;
    GraphicsProgram graphicsSingle, graphicsPair, graphicsMulti, sharedGraphics;
    GraphicsProgram animatedGraphicsSingle, animatedGraphicsPair, animatedGraphicsMulti;
    std::unique_ptr<QOpenGLShaderProgram> pigment, sprites;
    std::unique_ptr<QOpenGLShaderProgram> artworkOnly, backgroundOnlyStatic, backgroundOnlyAnimated;
    std::unique_ptr<QOpenGLShaderProgram> artworkOnly2, backgroundOnlyAnimated2, backgroundOnlyMixed2;
    PigmentLocations pigmentLoc{};
    ArtworkOnlyLocations artworkOnlyLoc{};
    BackgroundStaticLocations backgroundStaticLoc{};
    BackgroundAnimatedLocations backgroundAnimatedLoc{};
    ArtworkOnly2Locations artworkOnly2Loc{};
    BackgroundAnimated2Locations backgroundAnimated2Loc{};
    BackgroundMixed2Locations backgroundMixed2Loc{};
    SpriteLocations spriteLoc{};
    std::array<PigmentFbo, 4> pigmentFbos{};
    std::array<PaletteLut, 4> paletteLuts{};
    uint64_t pigmentCacheTick = 0;
    uint64_t paletteLutTick = 0;
    uint64_t paintEpoch = 0;
    GLuint vao = 0;
    BufferAgeTracker bufferAgeTracker{};
    using GlxGetCurrentDisplayFn = void *(*)();
    using GlxGetCurrentDrawableFn = unsigned long (*)();
    using GlxQueryExtensionsStringFn = const char *(*)(void *, int);
    using GlxQueryDrawableFn = void (*)(void *, unsigned long, int, unsigned int *);
    GlxGetCurrentDisplayFn glxGetCurrentDisplay = nullptr;
    GlxGetCurrentDrawableFn glxGetCurrentDrawable = nullptr;
    GlxQueryDrawableFn glxQueryDrawable = nullptr;
    bool bufferAgeSupported = false;
    unsigned long lastGlxDrawable = 0;
    QByteArray error;
    bool captureRequested = false;
    std::mutex captureMutex;
    std::vector<uint8_t> captured;
    RsCallbacks callbacks;
    std::mutex renderCallbackMutex;
    QSize renderSize;
    double renderScale = 1.0;
    uint32_t renderRate = 60000;
    std::atomic<uint64_t> nextSerial{0};
    std::atomic<uint64_t> renderedSerial{0};
    std::atomic<bool> renderedNotifyPainted{false};

    RsWindow(uint32_t width,uint32_t height,bool fullscreen,RsCallbacks input)
        : callbacks(input) {
        QSurfaceFormat format;
        format.setVersion(3,3);
        format.setProfile(QSurfaceFormat::CoreProfile);
        format.setAlphaBufferSize(0);
        format.setDepthBufferSize(0);
        format.setStencilBufferSize(0);
        format.setSwapBehavior(QSurfaceFormat::DoubleBuffer);
        format.setSwapInterval(1);
        QSurfaceFormat::setDefaultFormat(format);
        application = std::make_unique<QGuiApplication>(argc,argv);
        application->setApplicationName("io.roonscape.Renderer");
        application->setDesktopFileName("io.roonscape.Renderer");
        renderContext = std::make_unique<QOpenGLContext>();
        renderContext->setFormat(format);
        if (!renderContext->create()) throw std::runtime_error("Cannot create OpenGL context");
        worker = std::make_shared<UploadWorker>(renderContext.get());
        window = std::make_unique<Window>(callbacks);
        window->setFormat(format);
        window->setTitle("RoonScape");
        window->resize(int(width),int(height));
        renderWake = new QTimer(window.get());
        renderWake->setSingleShot(true);
        renderWake->setTimerType(Qt::PreciseTimer);
        QObject::connect(renderWake,&QTimer::timeout,window.get(),[this] { scheduleGuiUpdate(); });
        window->onExpose = [this] { handleExpose(); };
        window->onResize = [this] { handleResize(); };
        window->onSurfaceAboutToBeDestroyed = [this] { handleSurfaceAboutToBeDestroyed(); };
        QObject::connect(window.get(),&QWindow::screenChanged,window.get(),[this] {
            pushGuiSnapshot(false, true);
            scheduleGuiUpdate();
        });
        sharedSize = window->size();
        sharedScale = window->devicePixelRatio();
        sharedRate = windowRefreshRate();
        renderThread = std::make_unique<RenderThread>([this] { renderLoop(); });
        renderContext->moveToThread(renderThread.get());
        renderThread->start();
        if (fullscreen) {
            // Bare X11 sessions have no window manager to honor the state hint.
            if (application->screens().size()==1) window->setGeometry(window->screen()->geometry());
            window->showFullScreen();
        } else window->show();
    }
    ~RsWindow() {
        stopRenderThread();
        if (window) window->hide();
        window.reset();
        current.reset();
        spareScene.reset();
        guiPendingScene.reset();
        sharedPendingScene.reset();
        worker.reset();
    }
    uint32_t windowRefreshRate() const {
        if (!window) return 60000;
        auto *scr = window->screen();
        const double hz = scr ? scr->refreshRate() : 60.0;
        if (!std::isfinite(hz) || hz < 1.0) return 60000;
        return uint32_t(std::llround(hz * 1000.0));
    }
    void pushGuiSnapshot(bool requestFrame, bool invalidateSurface) {
        bool notify = false;
        {
            std::lock_guard lock(renderMutex);
            const QSize nextSize = window ? window->size() : QSize();
            const double nextScale = window ? window->devicePixelRatio() : 1.0;
            const uint32_t nextRate = windowRefreshRate();
            const bool nextExposed = window && window->isExposed()
                && nextSize.width() > 0 && nextSize.height() > 0;
            if (nextSize != sharedSize || nextScale != sharedScale || invalidateSurface) {
                sharedSurfaceInvalidated = true;
            }
            sharedSize = nextSize;
            sharedScale = nextScale;
            sharedRate = nextRate;
            sharedExposed = nextExposed;
            if (guiPendingScene) {
                sharedPendingScene = std::move(guiPendingScene);
                requestFrame = true;
            }
            if (guiCapturePending) {
                sharedCapturePending = true;
                guiCapturePending = false;
                requestFrame = true;
            }
            if (requestFrame && nextExposed) {
                sharedFrameRequested = true;
                notify = true;
            } else if (nextExposed && sharedAnimationActive) {
                notify = true;
            }
        }
        if (notify) renderCond.notify_one();
    }
    void runGuiUpdate() {
        guiUpdateScheduled = false;
        if (!window) return;
        const QSize sz = window->size();
        const uint32_t rate = windowRefreshRate();
        inGuiUpdate = true;
        if (callbacks.update && sz.width() > 0 && sz.height() > 0) {
            callbacks.update(callbacks.context, rs_clock_micros(),
                uint32_t(sz.width()), uint32_t(sz.height()), rate);
        }
        inGuiUpdate = false;
        pushGuiSnapshot(true, false);
    }
    void scheduleGuiUpdate() {
        if (!window || guiUpdateScheduled) return;
        guiUpdateScheduled = true;
        QMetaObject::invokeMethod(window.get(), [this] { runGuiUpdate(); }, Qt::QueuedConnection);
    }
    void setAnimationActive(bool active) {
        bool notify = false;
        {
            std::lock_guard lock(renderMutex);
            if (sharedAnimationActive != active) {
                sharedAnimationActive = active;
                notify = active && sharedExposed;
            }
        }
        if (notify) renderCond.notify_one();
    }
    void handleExpose() {
        const bool nowExposed = window && window->isExposed()
            && window->width() > 0 && window->height() > 0;
        if (nowExposed) {
            pushGuiSnapshot(false, true);
            scheduleGuiUpdate();
        } else {
            std::lock_guard lock(renderMutex);
            sharedExposed = false;
            sharedSurfaceInvalidated = true;
        }
    }
    void handleResize() {
        pushGuiSnapshot(false, true);
        scheduleGuiUpdate();
    }
    void handleSurfaceAboutToBeDestroyed() {
        std::unique_lock lock(renderMutex);
        if (sharedRenderExited) return;
        sharedExposed = false;
        sharedSurfaceInvalidated = true;
        sharedSurfaceTeardown = true;
        sharedSurfaceTeardownAck = false;
        renderCond.notify_one();
        teardownCond.wait(lock, [this] {
            return sharedSurfaceTeardownAck || sharedRenderExited;
        });
    }
    void stopRenderThread() {
        if (!renderThread) return;
        {
            std::lock_guard lock(renderMutex);
            sharedStopping = true;
        }
        renderCond.notify_one();
        renderThread->wait();
        renderThread.reset();
    }
    void renderLoop() {
        bool glInitialized = false;
        bool glCurrent = false;
        int consecutiveFastSwaps = 0;
        int64_t nextAnimatedMicros = 0;
        for (;;) {
            bool doTeardown = false;
            bool doStop = false;
            bool animatedFrame = false;
            bool invalidateSurface = false;
            {
                std::unique_lock lock(renderMutex);
                for (;;) {
                    if (sharedSurfaceTeardown) {
                        doTeardown = true;
                        break;
                    }
                    if (sharedStopping) {
                        doStop = true;
                        break;
                    }
                    if (sharedExposed && sharedFrameRequested) {
                        sharedFrameRequested = false;
                        animatedFrame = false;
                        break;
                    }
                    if (sharedExposed && sharedAnimationActive) {
                        const int64_t now = rs_clock_micros();
                        if (consecutiveFastSwaps >= 5 && nextAnimatedMicros > now) {
                            renderCond.wait_for(
                                lock,
                                std::chrono::microseconds(nextAnimatedMicros - now),
                                [this] {
                                    return sharedStopping || sharedSurfaceTeardown
                                        || !sharedExposed || sharedFrameRequested
                                        || !sharedAnimationActive;
                                });
                            continue;
                        }
                        animatedFrame = true;
                        break;
                    }
                    consecutiveFastSwaps = 0;
                    nextAnimatedMicros = 0;
                    renderCond.wait(lock, [this] {
                        return sharedStopping || sharedSurfaceTeardown
                            || (sharedExposed && (sharedFrameRequested || sharedAnimationActive));
                    });
                }
                if (!doTeardown && !doStop) {
                    renderSize = sharedSize;
                    renderScale = sharedScale;
                    renderRate = sharedRate;
                    if (sharedPendingScene) current = std::move(sharedPendingScene);
                    if (sharedCapturePending) {
                        captureRequested = true;
                        sharedCapturePending = false;
                    }
                    if (sharedSurfaceInvalidated) {
                        invalidateSurface = true;
                        sharedSurfaceInvalidated = false;
                    }
                }
            }
            if (doTeardown) {
                if (renderContext) {
                    if (glInitialized) {
                        if (window && (glCurrent || renderContext->makeCurrent(window.get()))) {
                            cleanup();
                            renderContext->doneCurrent();
                        } else {
                            cleanup();
                        }
                        glInitialized = false;
                    } else if (glCurrent) {
                        renderContext->doneCurrent();
                    }
                }
                glCurrent = false;
                {
                    std::lock_guard lock(renderMutex);
                    sharedSurfaceTeardown = false;
                    sharedSurfaceTeardownAck = true;
                }
                teardownCond.notify_all();
                continue;
            }
            if (doStop) {
                break;
            }
            if (!renderContext || !window || renderSize.width() <= 0 || renderSize.height() <= 0) {
                continue;
            }
            if (invalidateSurface) {
                bufferAgeTracker.invalidate();
            }
            const int64_t beginMicros = rs_clock_micros();
            submissionFrame = 0;
            submissionScene = 0;
            frameTime.store(beginMicros, std::memory_order_relaxed);
            frameSerial.fetch_add(1, std::memory_order_relaxed);
            const bool alreadyCurrent = glCurrent
                && !invalidateSurface
                && QOpenGLContext::currentContext() == renderContext.get()
                && renderContext->surface() == window.get();
            if (!alreadyCurrent) {
                if (!renderContext->makeCurrent(window.get())) {
                    glCurrent = false;
                    bufferAgeTracker.invalidate();
                    consecutiveFastSwaps = 0;
                    continue;
                }
                glCurrent = true;
            }
            bool shouldSwap = false;
            try {
                if (!glInitialized) {
                    initialize();
                    glInitialized = true;
                }
                const uint32_t bufferAge = queryBufferAge();
                shouldSwap = paint(bufferAge);
            } catch (const std::exception &e) {
                bufferAgeTracker.invalidate();
                submissionFrame = 0;
                submissionScene = 0;
                fail(e.what());
                break;
            }
            if (!shouldSwap) {
                consecutiveFastSwaps = 0;
                nextAnimatedMicros = 0;
                submissionFrame = 0;
                submissionScene = 0;
                continue;
            }
            renderContext->swapBuffers(window.get());
            const int64_t endMicros = rs_clock_micros();
            const auto serial = renderedSerial.load(std::memory_order_relaxed);
            const auto frame = frameSerial.load(std::memory_order_relaxed);
            const auto time = frameTime.load(std::memory_order_relaxed);
            const bool notify = renderedNotifyPainted.load(std::memory_order_relaxed);
            submissionFrame = 0;
            submissionScene = 0;
            if (notify) {
                QMetaObject::invokeMethod(window.get(), [this, serial, frame, time] {
                    if (callbacks.painted) callbacks.painted(callbacks.context, serial, frame, time);
                }, Qt::QueuedConnection);
            }
            const int64_t refreshMicros = std::max<int64_t>(
                1000,
                std::llround(1000000000.0 / double(std::max<uint32_t>(renderRate, 1000)))
            );
            const int64_t elapsedMicros = endMicros - beginMicros;
            if (animatedFrame) {
                if (elapsedMicros < refreshMicros / 2) {
                    if (consecutiveFastSwaps < 10) ++consecutiveFastSwaps;
                    nextAnimatedMicros = beginMicros + refreshMicros;
                } else {
                    consecutiveFastSwaps = 0;
                    nextAnimatedMicros = 0;
                }
            } else {
                consecutiveFastSwaps = 0;
                nextAnimatedMicros = 0;
            }
        }
        if (renderContext) {
            if (glInitialized) {
                if (window && (glCurrent || renderContext->makeCurrent(window.get()))) {
                    cleanup();
                    renderContext->doneCurrent();
                } else {
                    cleanup();
                }
                glInitialized = false;
            } else if (glCurrent) {
                renderContext->doneCurrent();
            }
            glCurrent = false;
        }
        renderContext.reset();
        {
            std::lock_guard lock(renderMutex);
            sharedRenderExited = true;
        }
        teardownCond.notify_all();
    }
    void fail(const char *message) {
        const QByteArray detail(message);
        QMetaObject::invokeMethod(window.get(),[this,detail] {
            error = detail;
            application->exit(1);
        },Qt::QueuedConnection);
    }
    std::unique_ptr<QOpenGLShaderProgram> program(const char *vertex,const char *fragment) {
        auto result = std::make_unique<QOpenGLShaderProgram>();
        if (!result->addShaderFromSourceCode(QOpenGLShader::Vertex,vertex)
            || !result->addShaderFromSourceCode(QOpenGLShader::Fragment,fragment) || !result->link())
            throw std::runtime_error(result->log().toStdString());
        return result;
    }
    GraphicsProgram initGraphicsProgram(const char *vertex, const char *fragment, size_t slotCapacity, bool animated) {
        GraphicsProgram p;
        p.shader = program(vertex, fragment);
        p.shader->bind();
        p.viewport = p.shader->uniformLocation("viewport");
        p.physicalViewport = p.shader->uniformLocation("physicalViewport");
        p.outerRect = p.shader->uniformLocation("outerRect");
        p.innerRect = p.shader->uniformLocation("innerRect");
        p.shader->setUniformValue("noise", 6);
        for (size_t i = 0; i < slotCapacity; ++i) {
            p.shader->setUniformValue(("art" + QByteArray::number(i)).constData(), int(i * 2));
            p.shader->setUniformValue(("gradient" + QByteArray::number(i)).constData(), int(i * 2 + 1));
            if (animated) p.shader->setUniformValue(("pigment" + QByteArray::number(i)).constData(), int(7 + i));
            const QByteArray prefix = "graphics[" + QByteArray::number(i) + "].";
            const auto loc = [&](const char *name) {
                return p.shader->uniformLocation((prefix + name).constData());
            };
            auto &s = p.graphics[i];
            s.bounds = loc("bounds");
            s.plateBounds = loc("plateBounds");
            s.background = loc("background");
            s.border = loc("border");
            s.plate = loc("plate");
            s.quiet = loc("quiet");
            s.muted = loc("muted");
            s.steps = loc("steps");
            s.borderWidth = loc("borderWidth");
            s.shadowRadius = loc("shadowRadius");
            s.shadowY = loc("shadowY");
            s.shadowAlpha = loc("shadowAlpha");
            s.weight = loc("weight");
            s.artworkOpacity = loc("artworkOpacity");
            s.hasArtwork = loc("hasArtwork");
            s.hasGradient = loc("hasGradient");
            s.hasPigmentCurrents = loc("hasPigmentCurrents");
            s.pigmentMirrored = loc("pigmentMirrored");
        }
        p.shader->release();
        return p;
    }
    void initialize() {
        if (graphicsSingle.shader) return;
        const char *fullscreenVertex=R"GLSL(#version 330 core
            void main() {
                vec2 p = vec2((gl_VertexID << 1)&2,gl_VertexID&2);
                gl_Position = vec4(p*2.0-1.0,0,1);
            }
        )GLSL";
        const char *regionVertex=R"GLSL(#version 330 core
            uniform vec2 physicalViewport;
            uniform vec4 outerRect;
            uniform vec4 innerRect;
            void main() {
                int strip = gl_VertexID / 6;
                vec4 r;
                if (strip == 0)      r = vec4(outerRect.x, outerRect.y, outerRect.z, innerRect.y);
                else if (strip == 1) r = vec4(outerRect.x, innerRect.w, outerRect.z, outerRect.w);
                else if (strip == 2) r = vec4(outerRect.x, innerRect.y, innerRect.x, innerRect.w);
                else                 r = vec4(innerRect.z, innerRect.y, outerRect.z, innerRect.w);
                int corner = gl_VertexID % 6;
                vec2 q = vec2(
                    (corner == 2 || corner == 3 || corner == 5) ? r.z : r.x,
                    (corner == 1 || corner == 4 || corner == 5) ? r.w : r.y
                );
                gl_Position = vec4(q.x / physicalViewport.x * 2.0 - 1.0,
                                   1.0 - q.y / physicalViewport.y * 2.0, 0.0, 1.0);
            }
        )GLSL";
        const char *artworkOnlyVertex=R"GLSL(#version 330 core
            uniform vec2 viewport, physicalViewport;
            uniform vec4 outerRect;
            uniform vec4 inside;
            out vec2 artUv;
            void main() {
                int corner = gl_VertexID % 6;
                vec2 q = vec2(
                    (corner == 2 || corner == 3 || corner == 5) ? outerRect.z : outerRect.x,
                    (corner == 1 || corner == 4 || corner == 5) ? outerRect.w : outerRect.y
                );
                vec2 p = q * (viewport / physicalViewport);
                artUv = (p - inside.xy) / inside.zw;
                gl_Position = vec4(q.x / physicalViewport.x * 2.0 - 1.0,
                                   1.0 - q.y / physicalViewport.y * 2.0, 0.0, 1.0);
            }
        )GLSL";
        const char *artworkOnlyFragment=R"GLSL(#version 330 core
            in vec2 artUv;
            out vec4 color;
            uniform float weight;
            uniform sampler2D art0;
            void main() {
                color = vec4(texture(art0, artUv).rgb * weight, 1.0);
            }
        )GLSL";
        const char *backgroundOnlyStaticFragment=R"GLSL(#version 330 core
            out vec4 color;
            uniform vec2 physicalViewport;
            uniform isampler2D noise;
            uniform isampler2D gradient0;
            uniform vec4 background, quiet;
            uniform uvec3 steps;
            uniform bool hasGradient;
            uniform float weight;
            void main() {
                ivec2 pixel = ivec2(gl_FragCoord.xy);
                pixel.y = int(physicalViewport.y) - 1 - pixel.y;
                vec3 bg = background.rgb;
                if (hasGradient) {
                    uvec2 upixel = uvec2(pixel);
                    uint index = (steps.x + upixel.x*steps.y + upixel.y*steps.z) >> 16;
                    if (index <= 13762u && quiet.a == 1.0) {
                        bg = quiet.rgb;
                    } else {
                        ivec4 entry = texelFetch(gradient0, ivec2(index & 255u, index >> 8), 0);
                        ivec3 value = entry.rgb;
                        if (entry.a != 0) value += texelFetch(noise, ivec2(upixel & uvec2(127u)), 0).rgb;
                        ivec3 rounded = (max(value, ivec3(0)) + 8192) >> 14;
                        bg = vec3(min(rounded, ivec3(255))) / 255.0;
                    }
                }
                color = vec4(bg * weight, 1.0);
            }
        )GLSL";
        const char *backgroundOnlyAnimatedFragment=R"GLSL(#version 330 core
            out vec4 color;
            uniform vec2 physicalViewport;
            uniform sampler2D pigment0;
            uniform bool pigmentMirrored;
            uniform float weight;
            vec3 ignDither(ivec2 pixel) {
                vec2 p = vec2(uvec2(pixel) & uvec2(127u));
                float d1 = fract(dot(p, vec2(0.06711056, 0.00583715)));
                float d2 = fract(dot(p, vec2(0.00583715, 0.06711056)) + 0.4173291);
                const vec3 m = vec3(52.9829189, 39.20495, 93.06832);
                return (fract(d1 * m) - fract(d2 * m)) * (1.0 / 255.0);
            }
            void main() {
                ivec2 pixel = ivec2(gl_FragCoord.xy);
                pixel.y = int(physicalViewport.y) - 1 - pixel.y;
                if (pigmentMirrored) pixel.x = int(physicalViewport.x) - 1 - pixel.x;
                vec2 uv = (vec2(pixel) + 0.5) / physicalViewport;
                vec3 bg = clamp(texture(pigment0, uv).rgb + ignDither(pixel), 0.0, 1.0);
                color = vec4(bg * weight, 1.0);
            }
        )GLSL";
        const char *artworkOnly2Vertex=R"GLSL(#version 330 core
            uniform vec2 viewport, physicalViewport;
            uniform vec4 outerRect;
            uniform vec4 inside0, inside1;
            out vec2 artUv0, artUv1;
            void main() {
                int corner = gl_VertexID % 6;
                vec2 q = vec2(
                    (corner == 2 || corner == 3 || corner == 5) ? outerRect.z : outerRect.x,
                    (corner == 1 || corner == 4 || corner == 5) ? outerRect.w : outerRect.y
                );
                vec2 p = q * (viewport / physicalViewport);
                artUv0 = (p - inside0.xy) / inside0.zw;
                artUv1 = (p - inside1.xy) / inside1.zw;
                gl_Position = vec4(q.x / physicalViewport.x * 2.0 - 1.0,
                                   1.0 - q.y / physicalViewport.y * 2.0, 0.0, 1.0);
            }
        )GLSL";
        const char *artworkOnly2Fragment=R"GLSL(#version 330 core
            in vec2 artUv0, artUv1;
            out vec4 color;
            uniform float weight0, weight1;
            uniform sampler2D art0, art1;
            void main() {
                vec3 result = vec3(0.0);
                if (weight0 > 0.0) result += texture(art0, artUv0).rgb * weight0;
                if (weight1 > 0.0) result += texture(art1, artUv1).rgb * weight1;
                color = vec4(result, 1.0);
            }
        )GLSL";
        const char *backgroundOnlyAnimated2Fragment=R"GLSL(#version 330 core
            out vec4 color;
            uniform vec2 physicalViewport;
            uniform sampler2D pigment0, pigment1;
            uniform bool mirrored0, mirrored1;
            uniform float weight0, weight1;
            vec3 ignDither(ivec2 pixel) {
                vec2 p = vec2(uvec2(pixel) & uvec2(127u));
                float d1 = fract(dot(p, vec2(0.06711056, 0.00583715)));
                float d2 = fract(dot(p, vec2(0.00583715, 0.06711056)) + 0.4173291);
                const vec3 m = vec3(52.9829189, 39.20495, 93.06832);
                return (fract(d1 * m) - fract(d2 * m)) * (1.0 / 255.0);
            }
            vec3 samplePigment(sampler2D tex, ivec2 basePixel, bool mirrored) {
                ivec2 pixel = basePixel;
                if (mirrored) pixel.x = int(physicalViewport.x) - 1 - pixel.x;
                vec2 uv = (vec2(pixel) + 0.5) / physicalViewport;
                return clamp(texture(tex, uv).rgb + ignDither(pixel), 0.0, 1.0);
            }
            void main() {
                ivec2 basePixel = ivec2(gl_FragCoord.xy);
                basePixel.y = int(physicalViewport.y) - 1 - basePixel.y;
                vec3 result = vec3(0.0);
                if (mirrored0 == mirrored1) {
                    ivec2 pixel = basePixel;
                    if (mirrored0) pixel.x = int(physicalViewport.x) - 1 - pixel.x;
                    vec2 uv = (vec2(pixel) + 0.5) / physicalViewport;
                    vec3 d = ignDither(pixel);
                    if (weight0 > 0.0) result += clamp(texture(pigment0, uv).rgb + d, 0.0, 1.0) * weight0;
                    if (weight1 > 0.0) result += clamp(texture(pigment1, uv).rgb + d, 0.0, 1.0) * weight1;
                } else {
                    if (weight0 > 0.0) result += samplePigment(pigment0, basePixel, mirrored0) * weight0;
                    if (weight1 > 0.0) result += samplePigment(pigment1, basePixel, mirrored1) * weight1;
                }
                color = vec4(result, 1.0);
            }
        )GLSL";
        const char *backgroundOnlyMixed2Fragment=R"GLSL(#version 330 core
            out vec4 color;
            uniform vec2 physicalViewport;
            uniform isampler2D noise;
            uniform isampler2D gradient0, gradient1;
            uniform sampler2D pigment0, pigment1;
            uniform vec4 background0, background1;
            uniform vec4 quiet0, quiet1;
            uniform uvec3 steps0, steps1;
            uniform bool hasGradient0, hasGradient1;
            uniform bool hasPigment0, hasPigment1;
            uniform bool mirrored0, mirrored1;
            uniform float weight0, weight1;
            ivec2 fragPixel() {
                ivec2 pixel = ivec2(gl_FragCoord.xy);
                pixel.y = int(physicalViewport.y) - 1 - pixel.y;
                return pixel;
            }
            vec3 ignDither(ivec2 pixel) {
                vec2 p = vec2(uvec2(pixel) & uvec2(127u));
                float d1 = fract(dot(p, vec2(0.06711056, 0.00583715)));
                float d2 = fract(dot(p, vec2(0.00583715, 0.06711056)) + 0.4173291);
                const vec3 m = vec3(52.9829189, 39.20495, 93.06832);
                return (fract(d1 * m) - fract(d2 * m)) * (1.0 / 255.0);
            }
            vec3 samplePigment(sampler2D tex, bool mirrored) {
                ivec2 pixel = fragPixel();
                if (mirrored) pixel.x = int(physicalViewport.x) - 1 - pixel.x;
                vec2 uv = (vec2(pixel) + 0.5) / physicalViewport;
                return clamp(texture(tex, uv).rgb + ignDither(pixel), 0.0, 1.0);
            }
            vec3 sampleGradient(uvec3 steps, vec4 quiet, isampler2D lookup) {
                uvec2 pixel = uvec2(fragPixel());
                uint index = (steps.x + pixel.x*steps.y + pixel.y*steps.z) >> 16;
                if (index <= 13762u && quiet.a == 1.0) return quiet.rgb;
                ivec4 entry = texelFetch(lookup, ivec2(index & 255u, index >> 8), 0);
                ivec3 value = entry.rgb;
                if (entry.a != 0) value += texelFetch(noise, ivec2(pixel & uvec2(127u)), 0).rgb;
                ivec3 rounded = (max(value, ivec3(0)) + 8192) >> 14;
                return vec3(min(rounded, ivec3(255))) / 255.0;
            }
            void main() {
                vec3 result = vec3(0.0);
                if (weight0 > 0.0) {
                    vec3 bg0 = hasPigment0 ? samplePigment(pigment0, mirrored0)
                             : (hasGradient0 ? sampleGradient(steps0, quiet0, gradient0) : background0.rgb);
                    result += bg0 * weight0;
                }
                if (weight1 > 0.0) {
                    vec3 bg1 = hasPigment1 ? samplePigment(pigment1, mirrored1)
                             : (hasGradient1 ? sampleGradient(steps1, quiet1, gradient1) : background1.rgb);
                    result += bg1 * weight1;
                }
                color = vec4(result, 1.0);
            }
        )GLSL";
        const auto graphicsVariant = [](const char *defines) {
            QByteArray source(graphics_shader);
            source.replace("#version 330 core\n", QByteArray("#version 330 core\n") + defines);
            return source;
        };
        graphicsSingle = initGraphicsProgram(regionVertex, graphicsVariant("#define GRAPHIC_COUNT 1\n").constData(), 1, false);
        graphicsPair = initGraphicsProgram(regionVertex, graphicsVariant("#define GRAPHIC_COUNT 2\n").constData(), 2, false);
        graphicsMulti = initGraphicsProgram(fullscreenVertex, graphicsVariant("#define GRAPHIC_COUNT 3\n").constData(), 3, false);
        sharedGraphics = initGraphicsProgram(fullscreenVertex, graphicsVariant("#define GRAPHIC_COUNT 3\n#define SHARED_GEOMETRY\n").constData(), 3, false);
        animatedGraphicsSingle = initGraphicsProgram(regionVertex, graphicsVariant("#define GRAPHIC_COUNT 1\n#define PIGMENT_CURRENTS\n").constData(), 1, true);
        animatedGraphicsPair = initGraphicsProgram(regionVertex, graphicsVariant("#define GRAPHIC_COUNT 2\n#define PIGMENT_CURRENTS\n").constData(), 2, true);
        animatedGraphicsMulti = initGraphicsProgram(fullscreenVertex, graphicsVariant("#define GRAPHIC_COUNT 3\n#define PIGMENT_CURRENTS\n").constData(), 3, true);

        artworkOnly = program(artworkOnlyVertex, artworkOnlyFragment);
        artworkOnly->bind();
        artworkOnly->setUniformValue("art0", 0);
        artworkOnlyLoc.viewport = artworkOnly->uniformLocation("viewport");
        artworkOnlyLoc.physicalViewport = artworkOnly->uniformLocation("physicalViewport");
        artworkOnlyLoc.outerRect = artworkOnly->uniformLocation("outerRect");
        artworkOnlyLoc.inside = artworkOnly->uniformLocation("inside");
        artworkOnlyLoc.weight = artworkOnly->uniformLocation("weight");
        artworkOnly->release();

        backgroundOnlyStatic = program(regionVertex, backgroundOnlyStaticFragment);
        backgroundOnlyStatic->bind();
        backgroundOnlyStatic->setUniformValue("noise", 6);
        backgroundOnlyStatic->setUniformValue("gradient0", 1);
        backgroundStaticLoc.physicalViewport = backgroundOnlyStatic->uniformLocation("physicalViewport");
        backgroundStaticLoc.outerRect = backgroundOnlyStatic->uniformLocation("outerRect");
        backgroundStaticLoc.innerRect = backgroundOnlyStatic->uniformLocation("innerRect");
        backgroundStaticLoc.background = backgroundOnlyStatic->uniformLocation("background");
        backgroundStaticLoc.quiet = backgroundOnlyStatic->uniformLocation("quiet");
        backgroundStaticLoc.steps = backgroundOnlyStatic->uniformLocation("steps");
        backgroundStaticLoc.hasGradient = backgroundOnlyStatic->uniformLocation("hasGradient");
        backgroundStaticLoc.weight = backgroundOnlyStatic->uniformLocation("weight");
        backgroundOnlyStatic->release();

        backgroundOnlyAnimated = program(regionVertex, backgroundOnlyAnimatedFragment);
        backgroundOnlyAnimated->bind();
        backgroundOnlyAnimated->setUniformValue("pigment0", 7);
        backgroundAnimatedLoc.physicalViewport = backgroundOnlyAnimated->uniformLocation("physicalViewport");
        backgroundAnimatedLoc.outerRect = backgroundOnlyAnimated->uniformLocation("outerRect");
        backgroundAnimatedLoc.innerRect = backgroundOnlyAnimated->uniformLocation("innerRect");
        backgroundAnimatedLoc.pigmentMirrored = backgroundOnlyAnimated->uniformLocation("pigmentMirrored");
        backgroundAnimatedLoc.weight = backgroundOnlyAnimated->uniformLocation("weight");
        backgroundOnlyAnimated->release();

        artworkOnly2 = program(artworkOnly2Vertex, artworkOnly2Fragment);
        artworkOnly2->bind();
        artworkOnly2->setUniformValue("art0", 0);
        artworkOnly2->setUniformValue("art1", 2);
        artworkOnly2Loc.viewport = artworkOnly2->uniformLocation("viewport");
        artworkOnly2Loc.physicalViewport = artworkOnly2->uniformLocation("physicalViewport");
        artworkOnly2Loc.outerRect = artworkOnly2->uniformLocation("outerRect");
        artworkOnly2Loc.inside0 = artworkOnly2->uniformLocation("inside0");
        artworkOnly2Loc.inside1 = artworkOnly2->uniformLocation("inside1");
        artworkOnly2Loc.weight0 = artworkOnly2->uniformLocation("weight0");
        artworkOnly2Loc.weight1 = artworkOnly2->uniformLocation("weight1");
        artworkOnly2->release();

        backgroundOnlyAnimated2 = program(regionVertex, backgroundOnlyAnimated2Fragment);
        backgroundOnlyAnimated2->bind();
        backgroundOnlyAnimated2->setUniformValue("pigment0", 7);
        backgroundOnlyAnimated2->setUniformValue("pigment1", 8);
        backgroundAnimated2Loc.physicalViewport = backgroundOnlyAnimated2->uniformLocation("physicalViewport");
        backgroundAnimated2Loc.outerRect = backgroundOnlyAnimated2->uniformLocation("outerRect");
        backgroundAnimated2Loc.innerRect = backgroundOnlyAnimated2->uniformLocation("innerRect");
        backgroundAnimated2Loc.mirrored0 = backgroundOnlyAnimated2->uniformLocation("mirrored0");
        backgroundAnimated2Loc.mirrored1 = backgroundOnlyAnimated2->uniformLocation("mirrored1");
        backgroundAnimated2Loc.weight0 = backgroundOnlyAnimated2->uniformLocation("weight0");
        backgroundAnimated2Loc.weight1 = backgroundOnlyAnimated2->uniformLocation("weight1");
        backgroundOnlyAnimated2->release();

        backgroundOnlyMixed2 = program(regionVertex, backgroundOnlyMixed2Fragment);
        backgroundOnlyMixed2->bind();
        backgroundOnlyMixed2->setUniformValue("noise", 6);
        backgroundOnlyMixed2->setUniformValue("gradient0", 1);
        backgroundOnlyMixed2->setUniformValue("gradient1", 3);
        backgroundOnlyMixed2->setUniformValue("pigment0", 7);
        backgroundOnlyMixed2->setUniformValue("pigment1", 8);
        backgroundMixed2Loc.physicalViewport = backgroundOnlyMixed2->uniformLocation("physicalViewport");
        backgroundMixed2Loc.outerRect = backgroundOnlyMixed2->uniformLocation("outerRect");
        backgroundMixed2Loc.innerRect = backgroundOnlyMixed2->uniformLocation("innerRect");
        backgroundMixed2Loc.background0 = backgroundOnlyMixed2->uniformLocation("background0");
        backgroundMixed2Loc.background1 = backgroundOnlyMixed2->uniformLocation("background1");
        backgroundMixed2Loc.quiet0 = backgroundOnlyMixed2->uniformLocation("quiet0");
        backgroundMixed2Loc.quiet1 = backgroundOnlyMixed2->uniformLocation("quiet1");
        backgroundMixed2Loc.steps0 = backgroundOnlyMixed2->uniformLocation("steps0");
        backgroundMixed2Loc.steps1 = backgroundOnlyMixed2->uniformLocation("steps1");
        backgroundMixed2Loc.hasGradient0 = backgroundOnlyMixed2->uniformLocation("hasGradient0");
        backgroundMixed2Loc.hasGradient1 = backgroundOnlyMixed2->uniformLocation("hasGradient1");
        backgroundMixed2Loc.hasPigment0 = backgroundOnlyMixed2->uniformLocation("hasPigment0");
        backgroundMixed2Loc.hasPigment1 = backgroundOnlyMixed2->uniformLocation("hasPigment1");
        backgroundMixed2Loc.mirrored0 = backgroundOnlyMixed2->uniformLocation("mirrored0");
        backgroundMixed2Loc.mirrored1 = backgroundOnlyMixed2->uniformLocation("mirrored1");
        backgroundMixed2Loc.weight0 = backgroundOnlyMixed2->uniformLocation("weight0");
        backgroundMixed2Loc.weight1 = backgroundOnlyMixed2->uniformLocation("weight1");
        backgroundOnlyMixed2->release();

        pigment = program(fullscreenVertex, pigment_shader);
        pigment->bind();
        pigment->setUniformValue("paletteLut", 0);
        pigmentLoc.fboSize = pigment->uniformLocation("fboSize");
        pigmentLoc.aspect = pigment->uniformLocation("aspect");
        pigmentLoc.poolMotion = pigment->uniformLocation("poolMotion[0]");
        pigmentLoc.poolColorRadius = pigment->uniformLocation("poolColorRadius[0]");
        pigmentLoc.flowBroad = pigment->uniformLocation("flowBroad");
        pigmentLoc.flowDetail = pigment->uniformLocation("flowDetail");
        pigmentLoc.railBounds = pigment->uniformLocation("railBounds");
        pigmentLoc.railLuminance = pigment->uniformLocation("railLuminance");
        pigmentLoc.live = pigment->uniformLocation("live");
        pigmentLoc.lightPalette = pigment->uniformLocation("lightPalette");
        pigmentLoc.darkPaletteOnly = pigment->uniformLocation("darkPaletteOnly");
        pigment->release();

        sprites = program(R"GLSL(#version 330 core
            uniform vec2 viewport;
            uniform vec4 bounds;
            uniform vec4 clip;
            uniform float angle;
            out vec2 position;
            out vec2 local;
            void main() {
                if (angle == 0.0) {
                    vec2 minP = max(bounds.xy - vec2(1.0), clip.xy - vec2(1.0));
                    vec2 maxP = min(bounds.xy + bounds.zw + vec2(1.0), clip.xy + clip.zw + vec2(1.0));
                    if (minP.x >= maxP.x || minP.y >= maxP.y) {
                        position = vec2(0.0);
                        local = vec2(0.0);
                        gl_Position = vec4(-2.0, -2.0, 0.0, 1.0);
                        return;
                    }
                    position = vec2((gl_VertexID & 1) == 1 ? maxP.x : minP.x,
                                    (gl_VertexID & 2) == 2 ? maxP.y : minP.y);
                    local = position - bounds.xy;
                } else {
                    vec2 corner = vec2((gl_VertexID & 1) == 1 ? 1.0 : -1.0,
                                       (gl_VertexID & 2) == 2 ? 1.0 : -1.0);
                    vec2 d = corner * (bounds.zw * 0.5 + vec2(1.0));
                    float c = cos(angle), s = sin(angle);
                    position = bounds.xy + bounds.zw * 0.5 + mat2(c, s, -s, c) * d;
                    local = d + bounds.zw * 0.5;
                }
                gl_Position = vec4(position / viewport * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
            }
        )GLSL", sprite_shader);
        sprites->bind();
        sprites->setUniformValue("image", 0);
        sprites->setUniformValue("foreground", 1);
        spriteLoc.viewport = sprites->uniformLocation("viewport");
        spriteLoc.bounds = sprites->uniformLocation("bounds");
        spriteLoc.uv = sprites->uniformLocation("uv");
        spriteLoc.clip = sprites->uniformLocation("clip");
        spriteLoc.tint = sprites->uniformLocation("tint");
        spriteLoc.secondary = sprites->uniformLocation("secondary");
        spriteLoc.radius = sprites->uniformLocation("radius");
        spriteLoc.angle = sprites->uniformLocation("angle");
        spriteLoc.fadeTop = sprites->uniformLocation("fadeTop");
        spriteLoc.fadeTopOrigin = sprites->uniformLocation("fadeTopOrigin");
        spriteLoc.fadeBottom = sprites->uniformLocation("fadeBottom");
        spriteLoc.dimming = sprites->uniformLocation("dimming");
        spriteLoc.kind = sprites->uniformLocation("kind");
        sprites->release();
        auto *context = QOpenGLContext::currentContext();
        auto *gl = context->extraFunctions();
        gl->glGenVertexArrays(1,&vao);
        gl->glDisable(GL_DEPTH_TEST);
        gl->glDisable(GL_STENCIL_TEST);
        gl->glDisable(GL_SCISSOR_TEST);
        gl->glDisable(GL_CULL_FACE);
        probeBufferAge(context);
    }
    void probeBufferAge(QOpenGLContext *context) {
        bufferAgeSupported = false;
        glxGetCurrentDisplay = nullptr;
        glxGetCurrentDrawable = nullptr;
        glxQueryDrawable = nullptr;
        lastGlxDrawable = 0;
        bufferAgeTracker.invalidate();
#if QT_CONFIG(xcb_glx_plugin)
        if (!context || !context->nativeInterface<QNativeInterface::QGLXContext>()) return;
        auto getDisplay = reinterpret_cast<GlxGetCurrentDisplayFn>(
            context->getProcAddress("glXGetCurrentDisplay"));
        auto getDrawable = reinterpret_cast<GlxGetCurrentDrawableFn>(
            context->getProcAddress("glXGetCurrentDrawable"));
        auto queryExtensions = reinterpret_cast<GlxQueryExtensionsStringFn>(
            context->getProcAddress("glXQueryExtensionsString"));
        auto queryDrawable = reinterpret_cast<GlxQueryDrawableFn>(
            context->getProcAddress("glXQueryDrawable"));
        if (!getDisplay || !getDrawable || !queryExtensions || !queryDrawable) return;
        void *display = getDisplay();
        const unsigned long drawable = getDrawable();
        if (!display || !drawable) return;
        constexpr int kGlxScreen = 0x800C;
        unsigned int screen = 0;
        queryDrawable(display, drawable, kGlxScreen, &screen);
        const char *extensions = queryExtensions(display, int(screen));
        if (!hasSpaceDelimitedToken(extensions, "GLX_EXT_buffer_age")) return;
        glxGetCurrentDisplay = getDisplay;
        glxGetCurrentDrawable = getDrawable;
        glxQueryDrawable = queryDrawable;
        lastGlxDrawable = drawable;
        bufferAgeSupported = true;
#else
        (void)context;
#endif
    }
    uint32_t queryBufferAge() {
        if (!bufferAgeSupported || !glxGetCurrentDisplay || !glxGetCurrentDrawable || !glxQueryDrawable) {
            return 0;
        }
        void *display = glxGetCurrentDisplay();
        const unsigned long drawable = glxGetCurrentDrawable();
        if (!display || !drawable) {
            bufferAgeTracker.invalidate();
            lastGlxDrawable = 0;
            return 0;
        }
        if (drawable != lastGlxDrawable) {
            bufferAgeTracker.invalidate();
            lastGlxDrawable = drawable;
            return 0;
        }
        constexpr int kGlxBackBufferAgeExt = 0x20F4;
        unsigned int age = 0;
        glxQueryDrawable(display, drawable, kGlxBackBufferAgeExt, &age);
        return uint32_t(age);
    }
    GLuint resolvePaletteLut(Gl *gl, const float palette[3][3]) {
        for (auto &entry : paletteLuts) {
            if (entry.valid && std::memcmp(entry.palette, palette, sizeof(entry.palette)) == 0) {
                entry.lastUsed = ++paletteLutTick;
                return entry.texture;
            }
        }
        PaletteLut *victim = nullptr;
        for (auto &entry : paletteLuts) {
            if (!entry.valid) { victim = &entry; break; }
            if (!victim || entry.lastUsed < victim->lastUsed) victim = &entry;
        }
        std::array<float, kPaletteLutWidth * 4> data{};
        buildPaletteLut(palette, data);
        gl->glActiveTexture(GL_TEXTURE0);
        const bool created = victim->texture == 0;
        if (created) gl->glGenTextures(1, &victim->texture);
        gl->glBindTexture(GL_TEXTURE_2D, victim->texture);
        if (created) {
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            gl->glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
            gl->glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA16F, kPaletteLutWidth, 1, 0, GL_RGBA, GL_FLOAT, data.data());
        } else {
            gl->glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
            gl->glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, kPaletteLutWidth, 1, GL_RGBA, GL_FLOAT, data.data());
        }
        std::memcpy(victim->palette, palette, sizeof(victim->palette));
        victim->valid = true;
        victim->lastUsed = ++paletteLutTick;
        return victim->texture;
    }
    void ensurePigmentFbo(Gl *gl, PigmentFbo &entry, int width, int height) {
        if (entry.fbo && entry.width == width && entry.height == height) return;
        gl->glActiveTexture(GL_TEXTURE0);
        if (!entry.texture) gl->glGenTextures(1, &entry.texture);
        gl->glBindTexture(GL_TEXTURE_2D, entry.texture);
        gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        gl->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        gl->glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA16F, width, height, 0, GL_RGBA, GL_FLOAT, nullptr);
        if (!entry.fbo) {
            gl->glGenFramebuffers(1, &entry.fbo);
            gl->glBindFramebuffer(GL_FRAMEBUFFER, entry.fbo);
            gl->glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, entry.texture, 0);
            if (gl->glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
                throw std::runtime_error("Cannot create Pigment Currents framebuffer");
        }
        gl->glBindTexture(GL_TEXTURE_2D, 0);
        entry.width = width;
        entry.height = height;
        entry.valid = false;
    }
    void cleanup() {
        graphicsSingle.reset();
        graphicsPair.reset();
        graphicsMulti.reset();
        sharedGraphics.reset();
        animatedGraphicsSingle.reset();
        animatedGraphicsPair.reset();
        animatedGraphicsMulti.reset();
        pigment.reset();
        sprites.reset();
        artworkOnly.reset();
        backgroundOnlyStatic.reset();
        backgroundOnlyAnimated.reset();
        artworkOnly2.reset();
        backgroundOnlyAnimated2.reset();
        backgroundOnlyMixed2.reset();
        if (auto *context = QOpenGLContext::currentContext()) {
            auto *gl = context->extraFunctions();
            gl->glFinish();
            if (worker) worker->clearPaintFences(gl);
            for (auto &entry : pigmentFbos) {
                if (entry.fbo) gl->glDeleteFramebuffers(1, &entry.fbo);
                if (entry.texture) gl->glDeleteTextures(1, &entry.texture);
                entry = {};
            }
            for (auto &entry : paletteLuts) {
                if (entry.texture) gl->glDeleteTextures(1, &entry.texture);
                entry = {};
            }
            if (vao) gl->glDeleteVertexArrays(1,&vao);
        } else {
            for (auto &entry : pigmentFbos) entry = {};
            for (auto &entry : paletteLuts) entry = {};
        }
        current.reset();
        spareScene.reset();
        vao = 0;
        bufferAgeTracker.invalidate();
        bufferAgeSupported = false;
        glxGetCurrentDisplay = nullptr;
        glxGetCurrentDrawable = nullptr;
        glxQueryDrawable = nullptr;
        lastGlxDrawable = 0;
    }
    bool paint(uint32_t bufferAge) {
        renderedNotifyPainted.store(false, std::memory_order_relaxed);
        {
            std::lock_guard lock(renderCallbackMutex);
            if (callbacks.render) callbacks.render(callbacks.context,frameTime.load(std::memory_order_relaxed),
                renderSize.width(),renderSize.height(),renderRate,renderScale);
        }
        auto *context = QOpenGLContext::currentContext();
        if (!context) {
            bufferAgeTracker.invalidate();
            return false;
        }
        auto *gl = context->extraFunctions();
        if (worker) worker->retirePaintFences(gl);
        const QSize physical = renderSize*renderScale;
        if (physical.width()<=0 || physical.height()<=0 || renderSize.width()<=0 || renderSize.height()<=0) {
            bufferAgeTracker.invalidate();
            return false;
        }
        if (!current || !graphicsSingle.shader || !pigment || !sprites) {
            gl->glViewport(0,0,physical.width(),physical.height());
            gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_TRUE);
            gl->glClearColor(0.0f,0.0f,0.0f,1.0f);
            gl->glClear(GL_COLOR_BUFFER_BIT);
            bufferAgeTracker.invalidate();
            return true;
        }
        bool didEmptyClear = false;
        bool hasCleanInnerArt = false;
        InnerArtKey cleanInnerArtKey{};
        for (auto &texture : current->textures) {
            if (texture->ready) {
                // Order the first draw after upload without blocking either
                // CPU thread or exposing partially uploaded image contents.
                gl->glWaitSync(texture->ready,0,GL_TIMEOUT_IGNORED);
                gl->glDeleteSync(texture->ready);
                texture->ready = nullptr;
            }
        }
        const int fboHeight = std::min(physical.height(), 216);
        const int fboWidth = std::max(1, std::min(physical.width(),
            int(std::lround(double(physical.width()) * double(fboHeight) / double(physical.height())))));
        const float logicalAspect = float(renderSize.width()) / float(renderSize.height());
        gl->glViewport(0,0,physical.width(),physical.height());
        gl->glDisable(GL_BLEND);
        gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_TRUE);
        if (current->graphics.empty()) {
            gl->glClearColor(0.0f,0.0f,0.0f,1.0f);
            gl->glClear(GL_COLOR_BUFFER_BIT);
            didEmptyClear = true;
        }
        gl->glBindVertexArray(vao);
        ++pigmentCacheTick;
        for (size_t batch=0;batch<current->graphics.size();batch+=3) {
            const size_t count = std::min<size_t>(3, current->graphics.size()-batch);
            const auto &first=current->graphics[batch];
            bool shared=first.artwork_bounds.width>0 && first.artwork_bounds.height>0;
            bool animated=false;
            GLuint noiseTexture = 0;
            std::array<GLuint, 3> batchPigmentTextures{0, 0, 0};
            bool usedOffscreenFbo = false;
            for (size_t local=0;local<count;++local) {
                const size_t i = batch+local;
                const auto &g=current->graphics[i];
                const bool slotAnimated = g.has_pigment_currents && g.weight>0;
                animated=animated || slotAnimated;
                if (current->graphicTextures[i][2]) noiseTexture=current->graphicTextures[i][2];
                shared=shared && current->opaqueArtwork[i] && g.artwork_opacity==1.0f
                    && vector(g.artwork_bounds)==vector(first.artwork_bounds)
                    && vector(g.plate_bounds)==vector(first.plate_bounds)
                    && g.border_width==first.border_width
                    && g.shadow_radius==first.shadow_radius && g.shadow_y==first.shadow_y;
                if (!slotAnimated) continue;
                const CanonicalPigmentKey key = canonicalPigmentKey(fboWidth, fboHeight, logicalAspect, g.pigment_currents);
                PigmentFbo *matched = nullptr;
                for (auto &entry : pigmentFbos) {
                    if (entry.valid && pigmentKeysEqual(entry.key, key)) {
                        matched = &entry;
                        break;
                    }
                }
                if (matched) {
                    matched->lastUsed = pigmentCacheTick;
                    batchPigmentTextures[local] = matched->texture;
                    continue;
                }
                PigmentFbo *victim = nullptr;
                PigmentFbo *unused = nullptr;
                for (auto &entry : pigmentFbos) {
                    if (entry.lastUsed == pigmentCacheTick) continue;
                    if (entry.fbo != 0) {
                        if (!entry.valid) { victim = &entry; break; }
                        if (!victim || entry.lastUsed < victim->lastUsed) victim = &entry;
                    } else if (!unused) {
                        unused = &entry;
                    }
                }
                if (!victim) victim = unused;
                if (!usedOffscreenFbo) {
                    usedOffscreenFbo = true;
                    gl->glDisable(GL_BLEND);
                    gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_TRUE);
                    pigment->bind();
                }
                ensurePigmentFbo(gl, *victim, fboWidth, fboHeight);
                const GLuint lutTexture = resolvePaletteLut(gl, g.pigment_currents.palette);
                gl->glBindFramebuffer(GL_FRAMEBUFFER, victim->fbo);
                gl->glViewport(0, 0, fboWidth, fboHeight);
                gl->glActiveTexture(GL_TEXTURE0);
                gl->glBindTexture(GL_TEXTURE_2D, lutTexture);
                gl->glUniform2f(pigmentLoc.fboSize, float(fboWidth), float(fboHeight));
                gl->glUniform1f(pigmentLoc.aspect, logicalAspect);
                setPigmentCurrents(pigmentLoc, *gl, g.pigment_currents);
                gl->glDrawArrays(GL_TRIANGLES, 0, 3);
                victim->key = key;
                victim->valid = true;
                victim->lastUsed = pigmentCacheTick;
                batchPigmentTextures[local] = victim->texture;
            }
            if (usedOffscreenFbo) {
                gl->glBindFramebuffer(GL_FRAMEBUFFER, 0);
                gl->glViewport(0, 0, physical.width(), physical.height());
            }
            const PixelRect fullRect{0, 0, physical.width(), physical.height()};
            const float logicalW = float(renderSize.width());
            const float logicalH = float(renderSize.height());
            const float physicalW = float(physical.width());
            const float physicalH = float(physical.height());
            if (batch == 0 && current->graphics.size() == 1) {
                const auto &g = current->graphics[0];
                const auto &textures = current->graphicTextures[0];
                gl->glDisable(GL_BLEND);
                gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_TRUE);
                if (g.weight <= 0.0f) {
                    gl->glClearColor(0.0f,0.0f,0.0f,1.0f);
                    gl->glClear(GL_COLOR_BUFFER_BIT);
                    didEmptyClear = true;
                    continue;
                }
                const SlotRegions reg = computeSlotRegions(g, current->opaqueArtwork[0], renderSize, physical);
                const PixelRect haloRect = reg.halo;
                const PixelRect innerRect = reg.inner;
                const float insideX = reg.insideX;
                const float insideY = reg.insideY;
                const float insideW = reg.insideW;
                const float insideH = reg.insideH;
                const auto drawBackground = [&](const PixelRect &outer, const PixelRect &inner, bool ring) {
                    if (animated) {
                        backgroundOnlyAnimated->bind();
                        gl->glUniform2f(backgroundAnimatedLoc.physicalViewport, physicalW, physicalH);
                        uniformPixelRect(gl, backgroundAnimatedLoc.outerRect, outer);
                        uniformPixelRect(gl, backgroundAnimatedLoc.innerRect, inner);
                        gl->glUniform1i(backgroundAnimatedLoc.pigmentMirrored, g.pigment_currents.mirrored ? 1 : 0);
                        gl->glUniform1f(backgroundAnimatedLoc.weight, g.weight);
                        gl->glActiveTexture(GL_TEXTURE7);
                        gl->glBindTexture(GL_TEXTURE_2D, batchPigmentTextures[0]);
                        gl->glDrawArrays(GL_TRIANGLES, ring ? 0 : 6, ring ? 24 : 6);
                    } else {
                        backgroundOnlyStatic->bind();
                        gl->glUniform2f(backgroundStaticLoc.physicalViewport, physicalW, physicalH);
                        uniformPixelRect(gl, backgroundStaticLoc.outerRect, outer);
                        uniformPixelRect(gl, backgroundStaticLoc.innerRect, inner);
                        uniformColor(gl, backgroundStaticLoc.background, g.background);
                        uniformColor(gl, backgroundStaticLoc.quiet, g.quiet);
                        gl->glUniform3ui(backgroundStaticLoc.steps, g.origin, g.step_x, g.step_y);
                        gl->glUniform1i(backgroundStaticLoc.hasGradient, textures[1] != 0 ? 1 : 0);
                        gl->glUniform1f(backgroundStaticLoc.weight, g.weight);
                        if (textures[1] != 0) {
                            gl->glActiveTexture(GL_TEXTURE6);
                            gl->glBindTexture(GL_TEXTURE_2D, noiseTexture);
                            gl->glActiveTexture(GL_TEXTURE1);
                            gl->glBindTexture(GL_TEXTURE_2D, textures[1]);
                        }
                        gl->glDrawArrays(GL_TRIANGLES, ring ? 0 : 6, ring ? 24 : 6);
                    }
                };
                // Region 1: outer pure background ring outside the decoration halo.
                if (haloRect.empty()) {
                    drawBackground(fullRect, {0, 0, 0, 0}, false);
                } else if (!haloRect.equals(fullRect)) {
                    drawBackground(fullRect, haloRect, true);
                }
                // Region 2: inner strictly-opaque artwork interior.
                if (!innerRect.empty()) {
                    const InnerArtKey artKey{
                        physical.width(),
                        physical.height(),
                        renderSize.width(),
                        renderSize.height(),
                        innerRect,
                        uint32_t(textures[0]),
                        current->artworkGenerations[0],
                        insideX,
                        insideY,
                        insideW,
                        insideH,
                        g.weight,
                        g.has_pigment_currents ? g.pigment_currents.mirrored : false,
                    };
                    const bool spriteOverlap = spritesOverlapInnerRect(
                        current->sprites.data(),
                        current->sprites.size(),
                        renderSize.width(),
                        renderSize.height(),
                        physical.width(),
                        physical.height(),
                        innerRect
                    );
                    const bool skipInnerArt = bufferAgeTracker.canSkipInnerArt(
                        bufferAge, artKey, spriteOverlap, captureRequested);
                    if (!skipInnerArt) {
                        artworkOnly->bind();
                        gl->glUniform2f(artworkOnlyLoc.viewport, logicalW, logicalH);
                        gl->glUniform2f(artworkOnlyLoc.physicalViewport, physicalW, physicalH);
                        uniformPixelRect(gl, artworkOnlyLoc.outerRect, innerRect);
                        gl->glUniform4f(artworkOnlyLoc.inside, insideX, insideY, insideW, insideH);
                        gl->glUniform1f(artworkOnlyLoc.weight, g.weight);
                        gl->glActiveTexture(GL_TEXTURE0);
                        gl->glBindTexture(GL_TEXTURE_2D, textures[0]);
                        gl->glDrawArrays(GL_TRIANGLES, 0, 6);
                    }
                    if (!spriteOverlap && !captureRequested) {
                        hasCleanInnerArt = true;
                        cleanInnerArtKey = artKey;
                    }
                }
                // Region 3: thin decoration halo ring (shadow, plate, border, AA edges).
                if (!haloRect.empty() && !innerRect.equals(haloRect)) {
                    auto &prog = animated ? animatedGraphicsSingle : graphicsSingle;
                    const auto &s = prog.graphics[0];
                    prog.shader->bind();
                    gl->glUniform2f(prog.viewport, logicalW, logicalH);
                    gl->glUniform2f(prog.physicalViewport, physicalW, physicalH);
                    uniformPixelRect(gl, prog.outerRect, haloRect);
                    uniformPixelRect(gl, prog.innerRect, innerRect.empty()
                        ? PixelRect{haloRect.x0, haloRect.y0, haloRect.x0, haloRect.y0}
                        : innerRect);
                    if (noiseTexture) {
                        gl->glActiveTexture(GL_TEXTURE6); gl->glBindTexture(GL_TEXTURE_2D, noiseTexture);
                    }
                    uniformRect(gl, s.bounds, g.artwork_bounds);
                    uniformRect(gl, s.plateBounds, g.plate_bounds);
                    gl->glUniform1f(s.borderWidth, g.border_width);
                    gl->glUniform1f(s.shadowRadius, g.shadow_radius);
                    gl->glUniform1f(s.shadowY, g.shadow_y);
                    uniformColor(gl, s.background, g.background);
                    uniformColor(gl, s.border, g.border);
                    uniformColor(gl, s.plate, g.plate);
                    uniformColor(gl, s.quiet, g.quiet);
                    uniformColor(gl, s.muted, g.muted);
                    gl->glUniform1i(s.hasArtwork, textures[0] != 0 ? 1 : 0);
                    gl->glUniform1f(s.artworkOpacity, g.artwork_opacity);
                    gl->glUniform1f(s.shadowAlpha, g.shadow_alpha);
                    gl->glUniform1f(s.weight, g.weight);
                    gl->glUniform1i(s.hasGradient, textures[1] != 0 ? 1 : 0);
                    if (animated) {
                        gl->glUniform1i(s.hasPigmentCurrents, g.has_pigment_currents ? 1 : 0);
                        gl->glUniform1i(s.pigmentMirrored, g.pigment_currents.mirrored ? 1 : 0);
                        gl->glActiveTexture(GL_TEXTURE7);
                        gl->glBindTexture(GL_TEXTURE_2D, batchPigmentTextures[0]);
                    }
                    gl->glUniform3ui(s.steps, g.origin, g.step_x, g.step_y);
                    gl->glActiveTexture(GL_TEXTURE0); gl->glBindTexture(GL_TEXTURE_2D, textures[0]);
                    gl->glActiveTexture(GL_TEXTURE1); gl->glBindTexture(GL_TEXTURE_2D, textures[1]);
                    gl->glDrawArrays(GL_TRIANGLES, innerRect.empty() ? 6 : 0, innerRect.empty() ? 6 : 24);
                }
                continue;
            }
            if (batch == 0 && current->graphics.size() == 2) {
                const auto &g0 = current->graphics[0];
                const auto &g1 = current->graphics[1];
                const auto &tex0 = current->graphicTextures[0];
                const auto &tex1 = current->graphicTextures[1];
                gl->glDisable(GL_BLEND);
                gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_TRUE);
                const bool active0 = g0.weight > 0.0f;
                const bool active1 = g1.weight > 0.0f;
                if (!active0 && !active1) {
                    gl->glClearColor(0.0f,0.0f,0.0f,1.0f);
                    gl->glClear(GL_COLOR_BUFFER_BIT);
                    didEmptyClear = true;
                    continue;
                }
                const SlotRegions reg0 = computeSlotRegions(g0, current->opaqueArtwork[0], renderSize, physical);
                const SlotRegions reg1 = computeSlotRegions(g1, current->opaqueArtwork[1], renderSize, physical);
                const PixelRect haloRect = unionPixelRect(reg0.halo, reg1.halo);
                PixelRect innerRect{};
                if (active0 && active1) innerRect = intersectPixelRect(reg0.inner, reg1.inner);
                else if (active0) innerRect = reg0.inner;
                else if (active1) innerRect = reg1.inner;
                const bool bothPigment = (!active0 || g0.has_pigment_currents)
                    && (!active1 || g1.has_pigment_currents);
                const auto drawBackground2 = [&](const PixelRect &outer, const PixelRect &inner, bool ring) {
                    if (bothPigment) {
                        backgroundOnlyAnimated2->bind();
                        gl->glUniform2f(backgroundAnimated2Loc.physicalViewport, physicalW, physicalH);
                        uniformPixelRect(gl, backgroundAnimated2Loc.outerRect, outer);
                        uniformPixelRect(gl, backgroundAnimated2Loc.innerRect, inner);
                        gl->glUniform1i(backgroundAnimated2Loc.mirrored0, g0.pigment_currents.mirrored ? 1 : 0);
                        gl->glUniform1i(backgroundAnimated2Loc.mirrored1, g1.pigment_currents.mirrored ? 1 : 0);
                        gl->glUniform1f(backgroundAnimated2Loc.weight0, g0.weight);
                        gl->glUniform1f(backgroundAnimated2Loc.weight1, g1.weight);
                        gl->glActiveTexture(GL_TEXTURE7);
                        gl->glBindTexture(GL_TEXTURE_2D, batchPigmentTextures[0]);
                        gl->glActiveTexture(GL_TEXTURE8);
                        gl->glBindTexture(GL_TEXTURE_2D, batchPigmentTextures[1]);
                        gl->glDrawArrays(GL_TRIANGLES, ring ? 0 : 6, ring ? 24 : 6);
                    } else {
                        backgroundOnlyMixed2->bind();
                        gl->glUniform2f(backgroundMixed2Loc.physicalViewport, physicalW, physicalH);
                        uniformPixelRect(gl, backgroundMixed2Loc.outerRect, outer);
                        uniformPixelRect(gl, backgroundMixed2Loc.innerRect, inner);
                        uniformColor(gl, backgroundMixed2Loc.background0, g0.background);
                        uniformColor(gl, backgroundMixed2Loc.background1, g1.background);
                        uniformColor(gl, backgroundMixed2Loc.quiet0, g0.quiet);
                        uniformColor(gl, backgroundMixed2Loc.quiet1, g1.quiet);
                        gl->glUniform3ui(backgroundMixed2Loc.steps0, g0.origin, g0.step_x, g0.step_y);
                        gl->glUniform3ui(backgroundMixed2Loc.steps1, g1.origin, g1.step_x, g1.step_y);
                        gl->glUniform1i(backgroundMixed2Loc.hasGradient0, tex0[1] != 0 ? 1 : 0);
                        gl->glUniform1i(backgroundMixed2Loc.hasGradient1, tex1[1] != 0 ? 1 : 0);
                        gl->glUniform1i(backgroundMixed2Loc.hasPigment0, g0.has_pigment_currents ? 1 : 0);
                        gl->glUniform1i(backgroundMixed2Loc.hasPigment1, g1.has_pigment_currents ? 1 : 0);
                        gl->glUniform1i(backgroundMixed2Loc.mirrored0, g0.pigment_currents.mirrored ? 1 : 0);
                        gl->glUniform1i(backgroundMixed2Loc.mirrored1, g1.pigment_currents.mirrored ? 1 : 0);
                        gl->glUniform1f(backgroundMixed2Loc.weight0, g0.weight);
                        gl->glUniform1f(backgroundMixed2Loc.weight1, g1.weight);
                        if (noiseTexture) {
                            gl->glActiveTexture(GL_TEXTURE6);
                            gl->glBindTexture(GL_TEXTURE_2D, noiseTexture);
                        }
                        gl->glActiveTexture(GL_TEXTURE1);
                        gl->glBindTexture(GL_TEXTURE_2D, tex0[1]);
                        gl->glActiveTexture(GL_TEXTURE3);
                        gl->glBindTexture(GL_TEXTURE_2D, tex1[1]);
                        gl->glActiveTexture(GL_TEXTURE7);
                        gl->glBindTexture(GL_TEXTURE_2D, batchPigmentTextures[0]);
                        gl->glActiveTexture(GL_TEXTURE8);
                        gl->glBindTexture(GL_TEXTURE_2D, batchPigmentTextures[1]);
                        gl->glDrawArrays(GL_TRIANGLES, ring ? 0 : 6, ring ? 24 : 6);
                    }
                };
                // Region 1: outer pure background ring outside the union of both decoration halos.
                if (haloRect.empty()) {
                    drawBackground2(fullRect, {0, 0, 0, 0}, false);
                } else if (!haloRect.equals(fullRect)) {
                    drawBackground2(fullRect, haloRect, true);
                }
                // Region 2: inner strictly-opaque artwork box covered by every active slot's opaque artwork.
                if (!innerRect.empty()) {
                    artworkOnly2->bind();
                    gl->glUniform2f(artworkOnly2Loc.viewport, logicalW, logicalH);
                    gl->glUniform2f(artworkOnly2Loc.physicalViewport, physicalW, physicalH);
                    uniformPixelRect(gl, artworkOnly2Loc.outerRect, innerRect);
                    gl->glUniform4f(artworkOnly2Loc.inside0, reg0.insideX, reg0.insideY, reg0.insideW, reg0.insideH);
                    gl->glUniform4f(artworkOnly2Loc.inside1, reg1.insideX, reg1.insideY, reg1.insideW, reg1.insideH);
                    gl->glUniform1f(artworkOnly2Loc.weight0, g0.weight);
                    gl->glUniform1f(artworkOnly2Loc.weight1, g1.weight);
                    gl->glActiveTexture(GL_TEXTURE0);
                    gl->glBindTexture(GL_TEXTURE_2D, tex0[0]);
                    gl->glActiveTexture(GL_TEXTURE2);
                    gl->glBindTexture(GL_TEXTURE_2D, tex1[0]);
                    gl->glDrawArrays(GL_TRIANGLES, 0, 6);
                }
                // Region 3: decoration halo ring using dedicated GRAPHIC_COUNT = 2 specialization.
                if (!haloRect.empty() && !innerRect.equals(haloRect)) {
                    auto &prog = animated ? animatedGraphicsPair : graphicsPair;
                    prog.shader->bind();
                    gl->glUniform2f(prog.viewport, logicalW, logicalH);
                    gl->glUniform2f(prog.physicalViewport, physicalW, physicalH);
                    uniformPixelRect(gl, prog.outerRect, haloRect);
                    uniformPixelRect(gl, prog.innerRect, innerRect.empty()
                        ? PixelRect{haloRect.x0, haloRect.y0, haloRect.x0, haloRect.y0}
                        : innerRect);
                    if (noiseTexture) {
                        gl->glActiveTexture(GL_TEXTURE6); gl->glBindTexture(GL_TEXTURE_2D, noiseTexture);
                    }
                    for (size_t i = 0; i < 2; ++i) {
                        const auto &s = prog.graphics[i];
                        const auto &g = current->graphics[i];
                        const auto &textures = current->graphicTextures[i];
                        uniformRect(gl, s.bounds, g.artwork_bounds);
                        uniformRect(gl, s.plateBounds, g.plate_bounds);
                        gl->glUniform1f(s.borderWidth, g.border_width);
                        gl->glUniform1f(s.shadowRadius, g.shadow_radius);
                        gl->glUniform1f(s.shadowY, g.shadow_y);
                        uniformColor(gl, s.background, g.background);
                        uniformColor(gl, s.border, g.border);
                        uniformColor(gl, s.plate, g.plate);
                        uniformColor(gl, s.quiet, g.quiet);
                        uniformColor(gl, s.muted, g.muted);
                        gl->glUniform1i(s.hasArtwork, textures[0] != 0 ? 1 : 0);
                        gl->glUniform1f(s.artworkOpacity, g.artwork_opacity);
                        gl->glUniform1f(s.shadowAlpha, g.shadow_alpha);
                        gl->glUniform1f(s.weight, g.weight);
                        gl->glUniform1i(s.hasGradient, textures[1] != 0 ? 1 : 0);
                        if (animated) {
                            gl->glUniform1i(s.hasPigmentCurrents, g.has_pigment_currents ? 1 : 0);
                            gl->glUniform1i(s.pigmentMirrored, g.pigment_currents.mirrored ? 1 : 0);
                            gl->glActiveTexture(GL_TEXTURE7 + i);
                            gl->glBindTexture(GL_TEXTURE_2D, batchPigmentTextures[i]);
                        }
                        gl->glUniform3ui(s.steps, g.origin, g.step_x, g.step_y);
                        gl->glActiveTexture(GL_TEXTURE0 + i * 2); gl->glBindTexture(GL_TEXTURE_2D, textures[0]);
                        gl->glActiveTexture(GL_TEXTURE0 + i * 2 + 1); gl->glBindTexture(GL_TEXTURE_2D, textures[1]);
                    }
                    gl->glDrawArrays(GL_TRIANGLES, innerRect.empty() ? 6 : 0, innerRect.empty() ? 6 : 24);
                }
                continue;
            }
            shared=shared && !animated && count==3;
            const size_t slotCapacity = (count == 1) ? 1 : ((count == 2) ? 2 : 3);
            auto &prog = (count == 1)
                ? (animated ? animatedGraphicsSingle : graphicsSingle)
                : ((count == 2)
                    ? (animated ? animatedGraphicsPair : graphicsPair)
                    : (animated ? animatedGraphicsMulti : (shared ? sharedGraphics : graphicsMulti)));
            prog.shader->bind();
            gl->glUniform2f(prog.viewport, logicalW, logicalH);
            gl->glUniform2f(prog.physicalViewport, physicalW, physicalH);
            if (count < 3) {
                uniformPixelRect(gl, prog.outerRect, fullRect);
                gl->glUniform4f(prog.innerRect, 0.0f, 0.0f, 0.0f, 0.0f);
            }
            if (noiseTexture) {
                gl->glActiveTexture(GL_TEXTURE6); gl->glBindTexture(GL_TEXTURE_2D,noiseTexture);
            }
            for (size_t i=0;i<slotCapacity;++i) {
                const auto &s = prog.graphics[i];
                if (i>=count) { gl->glUniform1f(s.weight, 0.0f); continue; }
                const auto &g = current->graphics[batch+i];
                const auto &textures = current->graphicTextures[batch+i];
                if (!shared || i==0) {
                    uniformRect(gl, s.bounds, g.artwork_bounds);
                    uniformRect(gl, s.plateBounds, g.plate_bounds);
                    gl->glUniform1f(s.borderWidth, g.border_width);
                    gl->glUniform1f(s.shadowRadius, g.shadow_radius);
                    gl->glUniform1f(s.shadowY, g.shadow_y);
                }
                uniformColor(gl, s.background, g.background);
                uniformColor(gl, s.border, g.border);
                uniformColor(gl, s.plate, g.plate);
                uniformColor(gl, s.quiet, g.quiet);
                if (!shared) {
                    uniformColor(gl, s.muted, g.muted);
                    gl->glUniform1i(s.hasArtwork, textures[0]!=0 ? 1 : 0);
                    gl->glUniform1f(s.artworkOpacity, g.artwork_opacity);
                }
                gl->glUniform1f(s.shadowAlpha, g.shadow_alpha);
                gl->glUniform1f(s.weight, g.weight);
                gl->glUniform1i(s.hasGradient, textures[1]!=0 ? 1 : 0);
                if (animated) {
                    gl->glUniform1i(s.hasPigmentCurrents, g.has_pigment_currents ? 1 : 0);
                    gl->glUniform1i(s.pigmentMirrored, g.pigment_currents.mirrored ? 1 : 0);
                    gl->glActiveTexture(GL_TEXTURE7+i);
                    gl->glBindTexture(GL_TEXTURE_2D,batchPigmentTextures[i]);
                }
                gl->glUniform3ui(s.steps, g.origin, g.step_x, g.step_y);
                gl->glActiveTexture(GL_TEXTURE0+i*2); gl->glBindTexture(GL_TEXTURE_2D,textures[0]);
                gl->glActiveTexture(GL_TEXTURE0+i*2+1); gl->glBindTexture(GL_TEXTURE_2D,textures[1]);
            }
            if (batch) {
                gl->glEnable(GL_BLEND);
                gl->glBlendFunc(GL_ONE,GL_ONE);
                gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_FALSE);
            } else {
                gl->glDisable(GL_BLEND);
                gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_TRUE);
            }
            gl->glDrawArrays(GL_TRIANGLES, count < 3 ? 6 : 0, count < 3 ? 6 : 3);
        }
        gl->glColorMask(GL_TRUE,GL_TRUE,GL_TRUE,GL_TRUE);
        if (!current->sprites.empty()) {
            gl->glEnable(GL_BLEND);
            gl->glBlendFunc(GL_ONE,GL_ONE_MINUS_SRC_ALPHA);
            sprites->bind();
            gl->glUniform2f(spriteLoc.viewport, float(renderSize.width()), float(renderSize.height()));
            GLuint boundTex0 = 0, boundTex1 = 0;
            bool tex0Bound = false, tex1Bound = false;
            for (size_t i=0;i<current->sprites.size();++i) {
                const auto &s = current->sprites[i];
                if (s.color.alpha<=0 || s.bounds.width<=0 || s.bounds.height<=0) continue;
                if (s.angle == 0.0f && (s.bounds.x + s.bounds.width + 1.0f <= s.clip.x
                    || s.bounds.x - 1.0f >= s.clip.x + s.clip.width
                    || s.bounds.y + s.bounds.height + 1.0f <= s.clip.y
                    || s.bounds.y - 1.0f >= s.clip.y + s.clip.height)) continue;
                const GLuint t0 = current->spriteTextures[i][0];
                const GLuint t1 = current->spriteTextures[i][1];
                if (t0 && (!tex0Bound || boundTex0 != t0)) {
                    gl->glActiveTexture(GL_TEXTURE0);
                    gl->glBindTexture(GL_TEXTURE_2D, t0);
                    boundTex0 = t0;
                    tex0Bound = true;
                }
                if (t1 && (!tex1Bound || boundTex1 != t1)) {
                    gl->glActiveTexture(GL_TEXTURE1);
                    gl->glBindTexture(GL_TEXTURE_2D, t1);
                    boundTex1 = t1;
                    tex1Bound = true;
                }
                uniformRect(gl, spriteLoc.bounds, s.bounds);
                uniformRect(gl, spriteLoc.uv, s.uv);
                uniformRect(gl, spriteLoc.clip, s.clip);
                uniformColor(gl, spriteLoc.tint, s.color);
                uniformColor(gl, spriteLoc.secondary, s.secondary);
                gl->glUniform1f(spriteLoc.radius, s.radius);
                gl->glUniform1f(spriteLoc.angle, s.angle);
                gl->glUniform1f(spriteLoc.fadeTop, s.fade_top);
                gl->glUniform1f(spriteLoc.fadeTopOrigin, s.fade_top_origin);
                gl->glUniform1f(spriteLoc.fadeBottom, s.fade_bottom);
                gl->glUniform1f(spriteLoc.dimming, s.dimming);
                gl->glUniform1i(spriteLoc.kind, GLint(s.kind));
                gl->glDrawArrays(GL_TRIANGLE_STRIP,0,4);
            }
            sprites->release();
        } else {
            gl->glUseProgram(0);
        }
        gl->glBindVertexArray(0);
        const bool wasCaptured = captureRequested;
        if (captureRequested) {
            captureRequested = false;
            std::vector<uint8_t> pixels(size_t(physical.width())*physical.height()*4);
            gl->glPixelStorei(GL_PACK_ALIGNMENT,1);
            gl->glReadPixels(0,0,physical.width(),physical.height(),GL_RGBA,GL_UNSIGNED_BYTE,pixels.data());
            std::lock_guard lock(captureMutex);
            captured.resize(pixels.size());
            const size_t stride=size_t(physical.width())*4;
            for (int y=0;y<physical.height();++y)
                std::memcpy(captured.data()+size_t(y)*stride,pixels.data()+size_t(physical.height()-y-1)*stride,stride);
        }
        if (wasCaptured || didEmptyClear) {
            bufferAgeTracker.invalidate();
        } else if (hasCleanInnerArt) {
            bufferAgeTracker.recordCleanInnerArt(cleanInnerArtKey);
        } else {
            bufferAgeTracker.recordUncleanFrame();
        }
        if (!current->textures.empty()) {
            const uint64_t epoch = ++paintEpoch;
            worker->recordPaintFence(gl, epoch);
            for (auto &texture : current->textures)
                texture->lastUseEpoch.store(epoch, std::memory_order_release);
        }
        const bool notifyPainted = current->notifyPainted || wasCaptured;
        current->notifyPainted = false;
        renderedSerial.store(current->serial,std::memory_order_relaxed);
        renderedNotifyPainted.store(notifyPainted,std::memory_order_relaxed);
        submissionFrame = frameSerial.load(std::memory_order_relaxed);
        submissionScene = current->serial;
        return true;
    }
};

struct RsImage { QImage pixels; bool hasAlpha; };

extern "C" {
uint64_t roonscape_submission_frame() { return submissionFrame; }
uint64_t roonscape_submission_scene() { return submissionScene; }
uint64_t roonscape_frame_serial() { return frameSerial.load(std::memory_order_relaxed); }
int64_t roonscape_frame_time_micros() { return frameTime.load(std::memory_order_relaxed); }
int64_t rs_clock_micros() {
    timespec time{};
    clock_gettime(CLOCK_MONOTONIC,&time);
    return time.tv_sec*1000000LL+time.tv_nsec/1000;
}
RsWindow *rs_window_new(uint32_t width,uint32_t height,bool fullscreen,RsCallbacks callbacks) {
    try { return new RsWindow(width,height,fullscreen,callbacks); }
    catch (const std::exception &error) { std::fprintf(stderr,"RoonScape window: %s\n",error.what()); return nullptr; }
}
int rs_window_run(RsWindow *window) { return window->application->exec(); }
void rs_window_callbacks(RsWindow *window,RsCallbacks callbacks) {
    {
        std::lock_guard lock(window->renderCallbackMutex);
        window->callbacks=callbacks;
        window->window->callbacks=callbacks;
    }
    if (!callbacks.update && !callbacks.render) {
        window->setAnimationActive(false);
    } else if (window->window->isExposed()) {
        window->scheduleGuiUpdate();
    }
}
void rs_window_delete(RsWindow *window) { delete window; }
void rs_window_quit(RsWindow *window) {
    QMetaObject::invokeMethod(window->window.get(),[window] { window->application->quit(); },Qt::QueuedConnection);
}
void rs_window_wake(RsWindow *window) {
    QMetaObject::invokeMethod(window->window.get(),[window] { window->scheduleGuiUpdate(); },Qt::QueuedConnection);
}
void rs_window_animate(RsWindow *window,bool active) {
    window->setAnimationActive(active);
}
void rs_window_render_animate(RsWindow *window,bool active) {
    window->setAnimationActive(active);
}
void rs_window_render_wake_after(RsWindow *window,int32_t milliseconds) {
    QMetaObject::invokeMethod(window->window.get(),[window,milliseconds] {
        if (milliseconds < 0) window->renderWake->stop();
        else window->renderWake->start(milliseconds);
    },Qt::QueuedConnection);
}
void rs_window_timer(RsWindow *window,uint32_t milliseconds,int32_t event) {
    auto *timer=new QTimer(window->window.get());
    QObject::connect(timer,&QTimer::timeout,window->window.get(),[window,event] {
        if (window->callbacks.input) window->callbacks.input(window->callbacks.context,event);
    });
    timer->start(int(milliseconds));
}
void rs_window_timer_once(RsWindow *window,uint32_t milliseconds,int32_t event) {
    QTimer::singleShot(int(milliseconds),Qt::PreciseTimer,window->window.get(),[window,event] {
        if (window->callbacks.input) window->callbacks.input(window->callbacks.context,event);
    });
}
void rs_window_icon(RsWindow *window,const uint8_t *rgba,uint32_t width,uint32_t height) {
    QImage image(rgba,int(width),int(height),int(width*4),QImage::Format_RGBA8888);
    window->window->setIcon(QIcon(QPixmap::fromImage(image)));
}
void rs_window_size(RsWindow *window,uint32_t *width,uint32_t *height) { *width=window->window->width(); *height=window->window->height(); }
double rs_window_scale(RsWindow *window) { return window->window->devicePixelRatio(); }
void rs_window_resize(RsWindow *window,uint32_t width,uint32_t height) { window->window->resize(width,height); }
void rs_window_watch(RsWindow *window,int fd,int32_t event) {
    auto *notifier = new QSocketNotifier(fd,QSocketNotifier::Read,window->window.get());
    QObject::connect(notifier,&QSocketNotifier::activated,window->window.get(),[window,event] {
        if (window->callbacks.input) window->callbacks.input(window->callbacks.context,event);
        window->scheduleGuiUpdate();
    });
}
uint64_t rs_window_scene(RsWindow *window,const RsGraphic *graphics,size_t graphicCount,const RsSprite *sprites,size_t spriteCount,bool direct,bool notify_painted) {
    std::shared_ptr<Scene> scene;
    if (direct && window->spareScene && window->spareScene.use_count() == 1) {
        scene = std::move(window->spareScene);
        scene->graphics.clear();
        scene->sprites.clear();
        scene->textures.clear();
        scene->graphicTextures.clear();
        scene->artworkGenerations.clear();
        scene->opaqueArtwork.clear();
        scene->spriteTextures.clear();
    } else {
        scene = std::make_shared<Scene>();
    }
    const uint64_t serial = window->nextSerial.fetch_add(1, std::memory_order_relaxed) + 1;
    scene->serial = serial;
    scene->notifyPainted = notify_painted;
    const auto retain = [&](const RsTexture *texture) -> GLuint {
        if (!texture) return 0;
        scene->textures.push_back(texture->texture);
        return texture->texture->id;
    };
    for (size_t i=0;i<graphicCount;++i) {
        scene->graphics.push_back(graphics[i]);
        scene->graphicTextures.push_back({retain(graphics[i].artwork),retain(graphics[i].gradient),retain(graphics[i].noise)});
        scene->artworkGenerations.push_back(graphics[i].artwork ? graphics[i].artwork->texture->generation : 0);
        scene->opaqueArtwork.push_back(graphics[i].artwork && graphics[i].artwork->texture->format==5);
    }
    for (size_t i=0;i<spriteCount;++i) {
        scene->sprites.push_back(sprites[i]);
        scene->spriteTextures.push_back({retain(sprites[i].texture),retain(sprites[i].foreground)});
    }
    if (direct) {
        window->spareScene = std::move(window->current);
        window->current = std::move(scene);
        if (window->spareScene && window->spareScene.use_count() == 1) {
            window->spareScene->textures.clear();
        }
    } else {
        window->guiPendingScene = std::move(scene);
        if (!window->inGuiUpdate) window->scheduleGuiUpdate();
    }
    return serial;
}
uint32_t rs_texture_maximum_size(RsWindow *window) { return window->worker->maximumTextureSize(); }
RsUpload *rs_texture_upload_start(RsWindow *window,uint32_t width,uint32_t height,uint32_t format,const void *pixels) {
    try {
        textureFormat(format);
        return new RsUpload{window->worker,window->worker->upload(width,height,format,pixels),width,height,format};
    } catch (const std::exception &error) { window->fail(error.what()); return nullptr; }
}
RsTexture *rs_texture_upload_finish(RsUpload *pending) {
    if (!pending) return nullptr;
    std::unique_ptr<RsUpload> upload(pending);
    auto prepared = upload->ready.get();
    if (!prepared.id) return nullptr;
    auto texture = std::make_shared<Texture>();
    texture->ready=prepared.ready;
    texture->id=prepared.id; texture->width=upload->width; texture->height=upload->height; texture->format=upload->format;
    texture->generation = nextTextureGeneration.fetch_add(1, std::memory_order_relaxed) + 1;
    texture->worker=upload->worker;
    return new RsTexture{std::move(texture)};
}
RsTexture *rs_texture_upload(RsWindow *window,uint32_t width,uint32_t height,uint32_t format,const void *pixels) {
    return rs_texture_upload_finish(rs_texture_upload_start(window,width,height,format,pixels));
}
RsImage *rs_image_decode(
    const char *path,
    uint32_t max_dim,
    uint32_t *width,
    uint32_t *height,
    uint32_t *intrinsic_width,
    uint32_t *intrinsic_height
) {
    QImageReader reader(QString::fromUtf8(path));
    const QSize headerSize = reader.size();
    QImage pixels;
    bool decoded = false;
    if (reader.format() == "jpeg" && headerSize.isValid()) {
        QFile file(QString::fromUtf8(path));
        if (file.open(QIODevice::ReadOnly)) {
            decoded = decodeJpeg(file.readAll(), headerSize, max_dim, pixels);
        }
    }
    if (!decoded && !reader.read(&pixels)) return nullptr;
    const QSize intrinsic = headerSize.isValid() ? headerSize : pixels.size();
    const bool hasAlpha = !decoded && pixels.hasAlphaChannel();
    if (!decoded) pixels = pixels.convertToFormat(QImage::Format_RGBA8888);
    if (pixels.isNull()) return nullptr;
    if (max_dim > 0 && std::max(pixels.width(), pixels.height()) > int(max_dim)) {
        QSize target = intrinsic.scaled(int(max_dim), int(max_dim), Qt::KeepAspectRatio);
        target.setWidth(std::max(1, target.width()));
        target.setHeight(std::max(1, target.height()));
        if (pixels.size() != target) {
            pixels = pixels.scaled(target, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
            if (pixels.isNull()) return nullptr;
            if (decoded) {
                if (pixels.format() != QImage::Format_RGB888) {
                    pixels = pixels.convertToFormat(QImage::Format_RGB888);
                }
                if (pixels.isNull()) return nullptr;
                zeroRgbRowPadding(pixels);
            } else if (pixels.format() != QImage::Format_RGBA8888) {
                pixels = pixels.convertToFormat(QImage::Format_RGBA8888);
                if (pixels.isNull()) return nullptr;
            }
        }
    }
    *width = uint32_t(pixels.width());
    *height = uint32_t(pixels.height());
    if (intrinsic_width) *intrinsic_width = uint32_t(intrinsic.width());
    if (intrinsic_height) *intrinsic_height = uint32_t(intrinsic.height());
    return new RsImage{std::move(pixels), hasAlpha};
}
RsImage *rs_image_palette(const RsImage *image) {
    QImage pixels=image->pixels.convertToFormat(image->hasAlpha ? QImage::Format_RGBA8888 : QImage::Format_RGB888);
    if (pixels.isNull()) return nullptr;
    const int used=pixels.width()*(image->hasAlpha ? 4 : 3);
    if (pixels.bytesPerLine()>used) for (int y=0;y<pixels.height();++y)
        std::memset(pixels.scanLine(y)+used,0,pixels.bytesPerLine()-used);
    return new RsImage{pixels,image->hasAlpha};
}
uint32_t rs_image_channels(const RsImage *image) { return image->pixels.format()==QImage::Format_RGB888 ? 3 : 4; }
uint32_t rs_image_stride(const RsImage *image) { return image->pixels.bytesPerLine(); }
bool rs_image_has_alpha(const RsImage *image) { return image->hasAlpha; }
const uint8_t *rs_image_pixels(const RsImage *image) { return image->pixels.constBits(); }
void rs_image_delete(RsImage *image) { delete image; }
RsTexture *rs_texture_clone(const RsTexture *texture) { return new RsTexture{texture->texture}; }
void rs_texture_delete(RsTexture *texture) { delete texture; }
const char *rs_window_error(RsWindow *window) { return window->error.constData(); }
bool rs_window_capture(RsWindow *window,uint8_t *output,size_t length) {
    std::lock_guard lock(window->captureMutex);
    if (window->captured.size()!=length) return false;
    std::memcpy(output,window->captured.data(),length);
    window->captured.clear();
    return true;
}
void rs_window_request_capture(RsWindow *window) {
    window->guiCapturePending=true;
    if (!window->inGuiUpdate) window->scheduleGuiUpdate();
}
struct RsBufferAgeTracker { BufferAgeTracker tracker; };
static InnerArtKey toInnerArtKey(const RsInnerArtKey &k) {
    return {
        k.physical_w, k.physical_h, k.logical_w, k.logical_h,
        {k.inner_x0, k.inner_y0, k.inner_x1, k.inner_y1},
        k.artwork_texture_id, k.artwork_generation,
        k.inside_x, k.inside_y, k.inside_w, k.inside_h, k.weight, k.mirrored,
    };
}
RsBufferAgeTracker *rs_buffer_age_new() { return new RsBufferAgeTracker(); }
void rs_buffer_age_delete(RsBufferAgeTracker *tracker) { delete tracker; }
void rs_buffer_age_invalidate(RsBufferAgeTracker *tracker) { tracker->tracker.invalidate(); }
bool rs_buffer_age_can_skip(const RsBufferAgeTracker *tracker, uint32_t buffer_age, const RsInnerArtKey *key, const RsSprite *sprites, size_t sprite_count, bool is_capture) {
    const InnerArtKey artKey = toInnerArtKey(*key);
    const bool overlap = spritesOverlapInnerRect(
        sprites, sprite_count, artKey.logicalW, artKey.logicalH, artKey.physicalW, artKey.physicalH, artKey.innerRect);
    return tracker->tracker.canSkipInnerArt(buffer_age, artKey, overlap, is_capture);
}
void rs_buffer_age_record_clean(RsBufferAgeTracker *tracker, const RsInnerArtKey *key) {
    tracker->tracker.recordCleanInnerArt(toInnerArtKey(*key));
}
void rs_buffer_age_record_unclean(RsBufferAgeTracker *tracker) {
    tracker->tracker.recordUncleanFrame();
}
}
