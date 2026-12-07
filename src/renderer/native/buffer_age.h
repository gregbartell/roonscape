#pragma once
#include "window.h"
#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>

namespace roonscape {

struct PixelRect {
    int x0 = 0, y0 = 0, x1 = 0, y1 = 0;
    bool empty() const { return x0 >= x1 || y0 >= y1; }
    bool equals(const PixelRect &other) const {
        return x0 == other.x0 && y0 == other.y0 && x1 == other.x1 && y1 == other.y1;
    }
};

struct InnerArtKey {
    int physicalW = 0;
    int physicalH = 0;
    int logicalW = 0;
    int logicalH = 0;
    PixelRect innerRect{};
    uint32_t artworkTextureId = 0;
    uint64_t artworkGeneration = 0;
    float insideX = 0.0f;
    float insideY = 0.0f;
    float insideW = 0.0f;
    float insideH = 0.0f;
    float weight = 0.0f;
    bool mirrored = false;

    bool equals(const InnerArtKey &other) const {
        return physicalW == other.physicalW
            && physicalH == other.physicalH
            && logicalW == other.logicalW
            && logicalH == other.logicalH
            && innerRect.equals(other.innerRect)
            && artworkTextureId == other.artworkTextureId
            && artworkGeneration == other.artworkGeneration
            && insideX == other.insideX
            && insideY == other.insideY
            && insideW == other.insideW
            && insideH == other.insideH
            && weight == other.weight
            && mirrored == other.mirrored;
    }
};

inline bool spritesOverlapInnerRect(
    const RsSprite *sprites,
    size_t spriteCount,
    int logicalW,
    int logicalH,
    int physicalW,
    int physicalH,
    const PixelRect &innerRect
) {
    if (!sprites || spriteCount == 0 || innerRect.empty()
        || logicalW <= 0 || logicalH <= 0 || physicalW <= 0 || physicalH <= 0) {
        return false;
    }
    const double sx = double(physicalW) / double(logicalW);
    const double sy = double(physicalH) / double(logicalH);
    for (size_t i = 0; i < spriteCount; ++i) {
        const auto &s = sprites[i];
        if (s.color.alpha <= 0.0f || s.bounds.width <= 0.0f || s.bounds.height <= 0.0f) continue;
        double minX = 0.0, minY = 0.0, maxX = 0.0, maxY = 0.0;
        if (s.angle == 0.0f) {
            minX = std::max(double(s.bounds.x) - 1.0, double(s.clip.x) - 1.0);
            minY = std::max(double(s.bounds.y) - 1.0, double(s.clip.y) - 1.0);
            maxX = std::min(double(s.bounds.x) + double(s.bounds.width) + 1.0,
                            double(s.clip.x) + double(s.clip.width) + 1.0);
            maxY = std::min(double(s.bounds.y) + double(s.bounds.height) + 1.0,
                            double(s.clip.y) + double(s.clip.height) + 1.0);
        } else {
            const double cx = double(s.bounds.x) + double(s.bounds.width) * 0.5;
            const double cy = double(s.bounds.y) + double(s.bounds.height) * 0.5;
            const double radius = std::hypot(double(s.bounds.width) * 0.5 + 1.0,
                                             double(s.bounds.height) * 0.5 + 1.0);
            minX = std::max(cx - radius, double(s.clip.x) - 1.0);
            minY = std::max(cy - radius, double(s.clip.y) - 1.0);
            maxX = std::min(cx + radius, double(s.clip.x) + double(s.clip.width) + 1.0);
            maxY = std::min(cy + radius, double(s.clip.y) + double(s.clip.height) + 1.0);
        }
        if (minX >= maxX || minY >= maxY) continue;
        const int px0 = int(std::floor(minX * sx)) - 1;
        const int py0 = int(std::floor(minY * sy)) - 1;
        const int px1 = int(std::ceil(maxX * sx)) + 1;
        const int py1 = int(std::ceil(maxY * sy)) + 1;
        if (px0 < innerRect.x1 && px1 > innerRect.x0 && py0 < innerRect.y1 && py1 > innerRect.y0) {
            return true;
        }
    }
    return false;
}

class BufferAgeTracker {
public:
    static constexpr size_t kHistoryCapacity = 6;

    struct FrameRecord {
        bool clean = false;
        InnerArtKey key{};
    };

    void invalidate() {
        historyLen = 0;
        writeIndex = 0;
    }

    size_t historyLength() const { return historyLen; }

    bool canSkipInnerArt(
        uint32_t bufferAge,
        const InnerArtKey &currentKey,
        bool hasSpriteOverlap,
        bool isCapture
    ) const {
        if (isCapture || hasSpriteOverlap || currentKey.innerRect.empty()
            || currentKey.artworkTextureId == 0 || currentKey.artworkGeneration == 0
            || currentKey.weight <= 0.0f) {
            return false;
        }
        if (bufferAge < 1 || bufferAge > historyLen || bufferAge > kHistoryCapacity) {
            return false;
        }
        const size_t idx = (writeIndex + kHistoryCapacity - size_t(bufferAge)) % kHistoryCapacity;
        const FrameRecord &prior = ring[idx];
        return prior.clean && prior.key.equals(currentKey);
    }

    void recordCleanInnerArt(const InnerArtKey &key) {
        ring[writeIndex] = {true, key};
        advance();
    }

    void recordUncleanFrame() {
        ring[writeIndex] = {false, {}};
        advance();
    }

private:
    void advance() {
        writeIndex = (writeIndex + 1) % kHistoryCapacity;
        if (historyLen < kHistoryCapacity) ++historyLen;
    }

    std::array<FrameRecord, kHistoryCapacity> ring{};
    size_t writeIndex = 0;
    size_t historyLen = 0;
};

} // namespace roonscape
