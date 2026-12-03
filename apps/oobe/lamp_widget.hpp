#pragma once

#include <FinnSDK/FinnSDK.hpp>

#include <QCoreApplication>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMatrix4x4>
#include <QMouseEvent>
#include <QPainter>
#include <QProcess>
#include <QQuaternion>
#include <QRadialGradient>
#include <QResizeEvent>
#include <QScreen>
#include <QStandardPaths>
#include <QTimer>
#include <QVector3D>
#include <QVector4D>
#include <QWidget>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <vector>

namespace finn::oobe {

struct GlbVertex {
    float px, py, pz;
    float nx, ny, nz;
};

struct GlbSubMesh {
    enum class Role { Shade, Cord, Bulb, GlowPlane };
    Role role = Role::Shade;
    QVector4D base_color{0.6f, 0.5f, 0.35f, 1.0f};
    QVector3D emissive{0.0f, 0.0f, 0.0f};
    QMatrix4x4 model_matrix;
    std::vector<GlbVertex> vertices;
    std::vector<uint16_t> indices;
};

namespace lamp_math {

struct Vec3 {
    float x = 0.0f;
    float y = 0.0f;
    float z = 0.0f;
};

inline Vec3 operator+(const Vec3& a, const Vec3& b) { return {a.x + b.x, a.y + b.y, a.z + b.z}; }
inline Vec3 operator-(const Vec3& a, const Vec3& b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
inline Vec3 operator*(const Vec3& a, float s) { return {a.x * s, a.y * s, a.z * s}; }
inline float dot(const Vec3& a, const Vec3& b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
inline float len_sq(const Vec3& a) { return dot(a, a); }
inline Vec3 normalize(const Vec3& a) {
    const float l2 = len_sq(a);
    if (l2 <= 1e-12f) return {0.0f, 1.0f, 0.0f};
    const float inv = 1.0f / std::sqrt(l2);
    return {a.x * inv, a.y * inv, a.z * inv};
}

// Fast polynomial atan2 approximation (max error < 0.005 rad, ~8x faster than std::atan2)
inline float fast_atan2(float y, float x) {
    const float ax = std::abs(x);
    const float ay = std::abs(y);
    const float mn = std::min(ax, ay);
    const float mx = std::max(ax, ay);
    if (mx < 1e-7f) return 0.0f;
    const float a = mn / mx;
    const float s = a * a;
    float r = ((-0.0464964749f * s + 0.15931422f) * s - 0.327622764f) * s * a + a;
    if (ay > ax) r = 1.57079637f - r;
    if (x < 0.0f) r = 3.14159274f - r;
    if (y < 0.0f) r = -r;
    return r;
}

// 1024-entry sine lookup table so linen micro-weave costs zero std::sin() per pixel
inline const std::array<float, 1024>& sin_lut() {
    static const std::array<float, 1024> kLut = []() {
        std::array<float, 1024> t{};
        constexpr float kTwoPi = 6.28318530717958647692f;
        for (int i = 0; i < 1024; ++i) {
            t[static_cast<size_t>(i)] = std::sin(kTwoPi * static_cast<float>(i) / 1024.0f);
        }
        return t;
    }();
    return kLut;
}

inline float fast_sin(float rad) {
    constexpr float kScale = 1024.0f / 6.28318530717958647692f;
    const int idx = static_cast<int>(rad * kScale) & 1023;
    return sin_lut()[static_cast<size_t>(idx)];
}

inline float pow3(float x) { return x * x * x; }
inline float pow7(float x) {
    const float x2 = x * x;
    const float x4 = x2 * x2;
    return x4 * x2 * x;
}
inline float pow28(float x) {
    const float x2 = x * x;
    const float x4 = x2 * x2;
    const float x8 = x4 * x4;
    const float x16 = x8 * x8;
    return x16 * x8 * x4;
}
inline float pow32(float x) {
    const float x2 = x * x;
    const float x4 = x2 * x2;
    const float x8 = x4 * x4;
    const float x16 = x8 * x8;
    return x16 * x16;
}

// Pre-rendered radial glow/shadow sprite (128x128 premultiplied ARGB32).
// Drawing a cached 128x128 sprite with SmoothPixmapTransform is 15-20x faster
// than evaluating huge software QRadialGradients across 1280x832 every frame.
struct RadialStop {
    qreal pos;
    QColor color;
};

inline QImage make_radial_sprite(int sz, std::initializer_list<RadialStop> stops) {
    QImage img(sz, sz, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    QPainter p(&img);
    p.setRenderHint(QPainter::Antialiasing, true);
    const qreal c = sz * 0.5;
    QRadialGradient g(QPointF(c, c), c);
    for (const auto& s : stops) {
        g.setColorAt(s.pos, s.color);
    }
    p.setPen(Qt::NoPen);
    p.setBrush(g);
    p.drawEllipse(QRectF(0.0, 0.0, sz, sz));
    return img;
}

}  // namespace lamp_math

inline void play_lamp_switch_sound(bool turning_on) {
    static const QString player = []() -> QString {
        QString p = QStandardPaths::findExecutable(QStringLiteral("pw-play"));
        if (p.isEmpty()) p = QStandardPaths::findExecutable(QStringLiteral("paplay"));
        return p;
    }();
    if (player.isEmpty()) return;

    const QString base_dir = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation);
    const QString dir = base_dir.isEmpty() ? QDir::tempPath() : base_dir;
    const QString wav_path = dir + (turning_on ? QStringLiteral("/finn-lamp-on.wav")
                                               : QStringLiteral("/finn-lamp-off.wav"));

    if (!QFileInfo::exists(wav_path)) {
        constexpr int kSampleRate = 44100;
        constexpr int kSamples = kSampleRate * 60 / 1000;  // 60ms crisp mechanical click
        QByteArray pcm(kSamples * 2, '\0');
        int16_t* dst = reinterpret_cast<int16_t*>(pcm.data());
        const float f_hi = turning_on ? 2450.0f : 1750.0f;
        const float f_mid = turning_on ? 920.0f : 660.0f;
        const float f_thud = turning_on ? 210.0f : 165.0f;

        for (int i = 0; i < kSamples; ++i) {
            const float t = static_cast<float>(i) / kSampleRate;
            const float e1 = std::exp(-t * 420.0f);
            const float t2 = std::max(0.0f, t - 0.011f);
            const float e2 = (t >= 0.011f) ? std::exp(-t2 * 135.0f) : 0.0f;
            const float env_thud = (t >= 0.011f) ? std::exp(-t2 * 85.0f) : 0.0f;

            const float sig = 0.25f * e1 * std::sin(2.0f * 3.1415926f * f_hi * t)
                            + 0.45f * e2 * std::sin(2.0f * 3.1415926f * f_hi * t2)
                            + 0.35f * e2 * std::sin(2.0f * 3.1415926f * f_mid * t2)
                            + 0.30f * env_thud * std::sin(2.0f * 3.1415926f * f_thud * t2);
            const int v = std::clamp(static_cast<int>(sig * 19000.0f), -32767, 32767);
            dst[i] = static_cast<int16_t>(v);
        }

        QFile f(wav_path);
        if (f.open(QIODevice::WriteOnly)) {
            const uint32_t data_sz = static_cast<uint32_t>(pcm.size());
            const uint32_t riff_sz = 36u + data_sz;
            const uint16_t audio_fmt = 1;
            const uint16_t channels = 1;
            const uint32_t sr = kSampleRate;
            const uint32_t byte_rate = kSampleRate * 2;
            const uint16_t block_align = 2;
            const uint16_t bps = 16;
            f.write("RIFF", 4);
            f.write(reinterpret_cast<const char*>(&riff_sz), 4);
            f.write("WAVEfmt ", 8);
            const uint32_t fmt_sz = 16;
            f.write(reinterpret_cast<const char*>(&fmt_sz), 4);
            f.write(reinterpret_cast<const char*>(&audio_fmt), 2);
            f.write(reinterpret_cast<const char*>(&channels), 2);
            f.write(reinterpret_cast<const char*>(&sr), 4);
            f.write(reinterpret_cast<const char*>(&byte_rate), 4);
            f.write(reinterpret_cast<const char*>(&block_align), 2);
            f.write(reinterpret_cast<const char*>(&bps), 2);
            f.write("data", 4);
            f.write(reinterpret_cast<const char*>(&data_sz), 4);
            f.write(pcm);
        }
    }
    QProcess::startDetached(player, {wav_path});
}

inline QString resolve_model_path(const QString& filename) {
    const QStringList candidates = {
        QStringLiteral("/usr/share/finn/models/") + filename,
        QStringLiteral("assets/models/") + filename,
        QCoreApplication::applicationDirPath() + QStringLiteral("/assets/models/") + filename,
        QCoreApplication::applicationDirPath() + QStringLiteral("/../share/finn/models/") + filename,
    };
    for (const QString& p : candidates) {
        if (QFileInfo::exists(p)) return p;
    }
    return {};
}

inline bool load_glb_meshes(const QString& path, std::vector<GlbSubMesh>& out_meshes) {
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly)) return false;
    const QByteArray raw = f.readAll();
    if (raw.size() < 20) return false;

    const auto* data = reinterpret_cast<const uint8_t*>(raw.constData());
    auto read_u32 = [&](int off) -> uint32_t {
        uint32_t v = 0;
        std::memcpy(&v, data + off, 4);
        return v;
    };
    auto read_f32 = [&](const uint8_t* ptr) -> float {
        float v = 0.0f;
        std::memcpy(&v, ptr, 4);
        return v;
    };

    if (read_u32(0) != 0x46546C67u || read_u32(4) != 2u) return false;

    int pos = 12;
    QByteArray json_bytes;
    QByteArray bin_bytes;
    while (pos + 8 <= raw.size()) {
        const uint32_t chunk_len = read_u32(pos);
        const uint32_t chunk_type = read_u32(pos + 4);
        pos += 8;
        if (pos + static_cast<int>(chunk_len) > raw.size()) break;
        if (chunk_type == 0x4E4F534Au) {
            json_bytes = raw.mid(pos, static_cast<int>(chunk_len));
        } else if (chunk_type == 0x004E4942u) {
            bin_bytes = raw.mid(pos, static_cast<int>(chunk_len));
        }
        pos += static_cast<int>(chunk_len);
    }
    if (json_bytes.isEmpty() || bin_bytes.isEmpty()) return false;

    const QJsonObject root = QJsonDocument::fromJson(json_bytes).object();
    const QJsonArray nodes = root[QStringLiteral("nodes")].toArray();
    const QJsonArray meshes = root[QStringLiteral("meshes")].toArray();
    const QJsonArray materials = root[QStringLiteral("materials")].toArray();
    const QJsonArray accessors = root[QStringLiteral("accessors")].toArray();
    const QJsonArray buffer_views = root[QStringLiteral("bufferViews")].toArray();

    std::vector<int> parent_idx(nodes.size(), -1);
    std::vector<QMatrix4x4> local_mats(nodes.size());
    for (int i = 0; i < nodes.size(); ++i) {
        const QJsonObject n = nodes[i].toObject();
        if (n.contains(QStringLiteral("matrix"))) {
            const QJsonArray m = n[QStringLiteral("matrix")].toArray();
            if (m.size() == 16) {
                float vals[16];
                for (int k = 0; k < 16; ++k) vals[k] = static_cast<float>(m[k].toDouble());
                local_mats[i] = QMatrix4x4(vals).transposed();
            }
        } else {
            QMatrix4x4 m;
            if (n.contains(QStringLiteral("translation"))) {
                const QJsonArray t = n[QStringLiteral("translation")].toArray();
                if (t.size() == 3) {
                    m.translate(static_cast<float>(t[0].toDouble()),
                                static_cast<float>(t[1].toDouble()),
                                static_cast<float>(t[2].toDouble()));
                }
            }
            if (n.contains(QStringLiteral("rotation"))) {
                const QJsonArray r = n[QStringLiteral("rotation")].toArray();
                if (r.size() == 4) {
                    m.rotate(QQuaternion(static_cast<float>(r[3].toDouble()),
                                         static_cast<float>(r[0].toDouble()),
                                         static_cast<float>(r[1].toDouble()),
                                         static_cast<float>(r[2].toDouble())));
                }
            }
            if (n.contains(QStringLiteral("scale"))) {
                const QJsonArray s = n[QStringLiteral("scale")].toArray();
                if (s.size() == 3) {
                    m.scale(static_cast<float>(s[0].toDouble()),
                            static_cast<float>(s[1].toDouble()),
                            static_cast<float>(s[2].toDouble()));
                }
            }
            local_mats[i] = m;
        }
        const QJsonArray ch = n[QStringLiteral("children")].toArray();
        for (const QJsonValue& cv : ch) {
            const int ci = cv.toInt(-1);
            if (ci >= 0 && ci < nodes.size()) parent_idx[ci] = i;
        }
    }

    auto world_mat = [&](int idx) {
        QMatrix4x4 res;
        std::vector<int> chain;
        for (int cur = idx; cur >= 0; cur = parent_idx[cur]) chain.push_back(cur);
        for (auto it = chain.rbegin(); it != chain.rend(); ++it) {
            res = res * local_mats[*it];
        }
        return res;
    };

    auto accessor_bytes = [&](int acc_idx, int& count, int& comp_type, int& stride) -> const uint8_t* {
        if (acc_idx < 0 || acc_idx >= accessors.size()) return nullptr;
        const QJsonObject acc = accessors[acc_idx].toObject();
        const int bv_idx = acc[QStringLiteral("bufferView")].toInt(-1);
        if (bv_idx < 0 || bv_idx >= buffer_views.size()) return nullptr;
        const QJsonObject bv = buffer_views[bv_idx].toObject();
        const int bv_off = bv[QStringLiteral("byteOffset")].toInt(0);
        const int acc_off = acc[QStringLiteral("byteOffset")].toInt(0);
        count = acc[QStringLiteral("count")].toInt(0);
        comp_type = acc[QStringLiteral("componentType")].toInt(0);
        stride = bv[QStringLiteral("byteStride")].toInt(0);
        const int total_off = bv_off + acc_off;
        if (total_off < 0 || total_off >= bin_bytes.size()) return nullptr;
        return reinterpret_cast<const uint8_t*>(bin_bytes.constData()) + total_off;
    };

    out_meshes.clear();
    for (int ni = 0; ni < nodes.size(); ++ni) {
        const QJsonObject n = nodes[ni].toObject();
        if (!n.contains(QStringLiteral("mesh"))) continue;
        const int mi = n[QStringLiteral("mesh")].toInt(-1);
        if (mi < 0 || mi >= meshes.size()) continue;

        const QJsonObject mesh_obj = meshes[mi].toObject();
        const QString mesh_name = mesh_obj[QStringLiteral("name")].toString();
        const QMatrix4x4 wmat = world_mat(ni);

        const QJsonArray prims = mesh_obj[QStringLiteral("primitives")].toArray();
        for (const QJsonValue& pv : prims) {
            const QJsonObject prim = pv.toObject();
            const QJsonObject attrs = prim[QStringLiteral("attributes")].toObject();
            const int pos_acc = attrs[QStringLiteral("POSITION")].toInt(-1);
            const int norm_acc = attrs[QStringLiteral("NORMAL")].toInt(-1);
            const int idx_acc = prim[QStringLiteral("indices")].toInt(-1);
            if (pos_acc < 0 || idx_acc < 0) continue;

            int v_count = 0, p_type = 0, p_stride = 0;
            const uint8_t* p_ptr = accessor_bytes(pos_acc, v_count, p_type, p_stride);
            if (!p_ptr || v_count <= 0 || p_type != 5126) continue;
            if (p_stride == 0) p_stride = 12;

            int n_count = 0, n_type = 0, n_stride = 0;
            const uint8_t* n_ptr = accessor_bytes(norm_acc, n_count, n_type, n_stride);
            if (n_stride == 0) n_stride = 12;

            int i_count = 0, i_type = 0, i_stride = 0;
            const uint8_t* i_ptr = accessor_bytes(idx_acc, i_count, i_type, i_stride);
            if (!i_ptr || i_count <= 0) continue;

            GlbSubMesh sub;
            sub.model_matrix = wmat;
            if (mesh_name.contains(QLatin1String("Cylinder.001")) ||
                mesh_name.contains(QLatin1String("Cylinder.003"))) {
                sub.role = GlbSubMesh::Role::Cord;
            } else if (mesh_name.contains(QLatin1String("Sphere"))) {
                sub.role = GlbSubMesh::Role::Bulb;
            } else if (mesh_name.contains(QLatin1String("Plane"))) {
                sub.role = GlbSubMesh::Role::GlowPlane;
            } else {
                sub.role = GlbSubMesh::Role::Shade;
            }

            const int mat_idx = prim[QStringLiteral("material")].toInt(-1);
            if (mat_idx >= 0 && mat_idx < materials.size()) {
                const QJsonObject mat = materials[mat_idx].toObject();
                const QJsonObject pbr = mat[QStringLiteral("pbrMetallicRoughness")].toObject();
                if (pbr.contains(QStringLiteral("baseColorFactor"))) {
                    const QJsonArray bc = pbr[QStringLiteral("baseColorFactor")].toArray();
                    if (bc.size() == 4) {
                        sub.base_color = QVector4D(
                            static_cast<float>(bc[0].toDouble()),
                            static_cast<float>(bc[1].toDouble()),
                            static_cast<float>(bc[2].toDouble()),
                            static_cast<float>(bc[3].toDouble()));
                    }
                }
                if (mat.contains(QStringLiteral("emissiveFactor"))) {
                    const QJsonArray ef = mat[QStringLiteral("emissiveFactor")].toArray();
                    if (ef.size() == 3) {
                        sub.emissive = QVector3D(
                            static_cast<float>(ef[0].toDouble()),
                            static_cast<float>(ef[1].toDouble()),
                            static_cast<float>(ef[2].toDouble()));
                    }
                }
            }

            sub.vertices.resize(static_cast<size_t>(v_count));
            for (int v = 0; v < v_count; ++v) {
                const uint8_t* vp = p_ptr + v * p_stride;
                GlbVertex gv{};
                gv.px = read_f32(vp);
                gv.py = read_f32(vp + 4);
                gv.pz = read_f32(vp + 8);
                if (n_ptr && n_type == 5126 && v < n_count) {
                    const uint8_t* np = n_ptr + v * n_stride;
                    gv.nx = read_f32(np);
                    gv.ny = read_f32(np + 4);
                    gv.nz = read_f32(np + 8);
                } else {
                    gv.ny = 1.0f;
                }
                sub.vertices[static_cast<size_t>(v)] = gv;
            }

            sub.indices.resize(static_cast<size_t>(i_count));
            for (int k = 0; k < i_count; ++k) {
                if (i_type == 5123) {
                    uint16_t val = 0;
                    const int step = i_stride > 0 ? i_stride : 2;
                    std::memcpy(&val, i_ptr + k * step, 2);
                    sub.indices[static_cast<size_t>(k)] = val;
                } else if (i_type == 5125) {
                    uint32_t val = 0;
                    const int step = i_stride > 0 ? i_stride : 4;
                    std::memcpy(&val, i_ptr + k * step, 4);
                    sub.indices[static_cast<size_t>(k)] = static_cast<uint16_t>(val);
                } else {
                    const int step = i_stride > 0 ? i_stride : 1;
                    sub.indices[static_cast<size_t>(k)] = *(i_ptr + k * step);
                }
            }

            if (sub.role == GlbSubMesh::Role::Cord) {
                // High-resolution 28-ring x 24-side flexible woven cord flaring cleanly
                // into a machined stepped brushed-brass collar at the shade neck.
                sub.vertices.clear();
                sub.indices.clear();
                constexpr int kRings = 28;
                constexpr int kSides = 24;
                for (int r = 0; r <= kRings; ++r) {
                    const float t = static_cast<float>(r) / kRings;
                    const float y = 6.05f - t * 2.10f;
                    float rad = 0.033f;
                    if (t >= 0.86f) {
                        const float cu = (t - 0.86f) / 0.14f;
                        // Subtle stepped brass ring + smooth flared neck collar
                        const float step_ring = (cu > 0.25f && cu < 0.48f) ? 0.012f : 0.0f;
                        rad = 0.033f + 0.088f * (cu * cu * (3.0f - 2.0f * cu)) + step_ring;
                    }
                    for (int s = 0; s < kSides; ++s) {
                        const float ang = static_cast<float>(s) * (2.0f * 3.14159265f / kSides);
                        const float nx = std::cos(ang);
                        const float nz = std::sin(ang);
                        sub.vertices.push_back({nx * rad, y, nz * rad, nx, 0.0f, nz});
                    }
                }
                for (int r = 0; r < kRings; ++r) {
                    for (int s = 0; s < kSides; ++s) {
                        const int s_next = (s + 1) % kSides;
                        const uint16_t a = static_cast<uint16_t>(r * kSides + s);
                        const uint16_t b = static_cast<uint16_t>(r * kSides + s_next);
                        const uint16_t c = static_cast<uint16_t>((r + 1) * kSides + s);
                        const uint16_t d = static_cast<uint16_t>((r + 1) * kSides + s_next);
                        sub.indices.push_back(a);
                        sub.indices.push_back(c);
                        sub.indices.push_back(b);
                        sub.indices.push_back(b);
                        sub.indices.push_back(c);
                        sub.indices.push_back(d);
                    }
                }
            } else if (sub.role == GlbSubMesh::Role::Bulb) {
                // Replace the coarse 135-vert GLB sphere with a high-res 20x32 smooth
                // opal-glass bulb sphere matching the exact bounding center and radius
                // so the bulb silhouette is perfectly round even at 2x Retina.
                float min_x = 1e9f, max_x = -1e9f, min_y = 1e9f, max_y = -1e9f, min_z = 1e9f, max_z = -1e9f;
                for (const auto& gv : sub.vertices) {
                    min_x = std::min(min_x, gv.px); max_x = std::max(max_x, gv.px);
                    min_y = std::min(min_y, gv.py); max_y = std::max(max_y, gv.py);
                    min_z = std::min(min_z, gv.pz); max_z = std::max(max_z, gv.pz);
                }
                const float cx = 0.5f * (min_x + max_x);
                const float cy = 0.5f * (min_y + max_y);
                const float cz = 0.5f * (min_z + max_z);
                const float rx = std::max(0.05f, 0.5f * (max_x - min_x));
                const float ry = std::max(0.05f, 0.5f * (max_y - min_y));
                const float rz = std::max(0.05f, 0.5f * (max_z - min_z));

                sub.vertices.clear();
                sub.indices.clear();
                constexpr int kStacks = 20;
                constexpr int kSlices = 32;
                constexpr float kPi = 3.14159265358979323846f;
                for (int st = 0; st <= kStacks; ++st) {
                    const float phi = kPi * static_cast<float>(st) / kStacks;
                    const float sp = std::sin(phi);
                    const float cp = std::cos(phi);
                    for (int sl = 0; sl < kSlices; ++sl) {
                        const float th = 2.0f * kPi * static_cast<float>(sl) / kSlices;
                        const float nx = sp * std::cos(th);
                        const float ny = cp;
                        const float nz = sp * std::sin(th);
                        sub.vertices.push_back({cx + nx * rx, cy + ny * ry, cz + nz * rz, nx, ny, nz});
                    }
                }
                for (int st = 0; st < kStacks; ++st) {
                    for (int sl = 0; sl < kSlices; ++sl) {
                        const int sl_next = (sl + 1) % kSlices;
                        const uint16_t a = static_cast<uint16_t>(st * kSlices + sl);
                        const uint16_t b = static_cast<uint16_t>(st * kSlices + sl_next);
                        const uint16_t c = static_cast<uint16_t>((st + 1) * kSlices + sl);
                        const uint16_t d = static_cast<uint16_t>((st + 1) * kSlices + sl_next);
                        sub.indices.push_back(a);
                        sub.indices.push_back(b);
                        sub.indices.push_back(c);
                        sub.indices.push_back(b);
                        sub.indices.push_back(d);
                        sub.indices.push_back(c);
                    }
                }
            } else if (sub.role == GlbSubMesh::Role::Shade) {
                // Designer ivory-alabaster linen shade inspired by luxury ceramic/linen lamps (#F8F4EC)
                sub.base_color.setX(0.97f);
                sub.base_color.setY(0.95f);
                sub.base_color.setZ(0.91f);
            }
            out_meshes.push_back(std::move(sub));
        }
    }
    return !out_meshes.empty();
}

// Interactive 3D pendant lamp widget using finn_lamp_lit.glb / finn_lamp_unlit.glb.
// Renders at FULL native / HiDPI resolution with:
//   - Tight dirty-bbox clearing & blitting (only touches the ~20% lamp area)
//   - Incremental scanline edge-function Z-buffer rasterizer with early-Z reject
//   - Fast polynomial math + LUT micro-weave (zero pow/sin/atan2 in inner loop)
//   - Post-pass silhouette edge anti-aliasing for razor-sharp Blender-grade edges
//   - Pre-rendered 128x128 radial atmospheric glow & shadow sprites
//   - Display-synchronized 60/120/144/240 Hz dt-driven damped pendulum physics
class OobeLamp3DWidget final : public QWidget {
    Q_OBJECT

public:
    explicit OobeLamp3DWidget(QWidget* parent = nullptr) : QWidget(parent) {
        setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
        setMinimumSize(320, 440);
        setCursor(Qt::OpenHandCursor);

        const bool dark = finn::ui::FinnThemeManager::instance().isDark();
        light_anim_ = dark ? 0.0f : 1.0f;
        target_light_ = light_anim_;

        const QString lit_path = resolve_model_path(QStringLiteral("finn_lamp_lit.glb"));
        if (!lit_path.isEmpty()) {
            load_glb_meshes(lit_path, meshes_);
        }
        if (meshes_.empty()) {
            const QString unlit_path = resolve_model_path(QStringLiteral("finn_lamp_unlit.glb"));
            if (!unlit_path.isEmpty()) load_glb_meshes(unlit_path, meshes_);
        }

        initAtmosphericSprites();

        int interval_ms = 16;
        if (QScreen* screen = QGuiApplication::primaryScreen()) {
            const qreal hz = screen->refreshRate();
            if (hz >= 30.0 && hz <= 240.0) {
                interval_ms = std::clamp(static_cast<int>(std::floor(1000.0 / hz)), 4, 16);
            }
        }
        timer_.setTimerType(Qt::PreciseTimer);
        timer_.setInterval(interval_ms);
        connect(&timer_, &QTimer::timeout, this, &OobeLamp3DWidget::stepPhysics);

        connect(&finn::ui::FinnThemeManager::instance(),
                &finn::ui::FinnThemeManager::themeChanged,
                this, [this]() {
                    const bool is_dark = finn::ui::FinnThemeManager::instance().isDark();
                    const float next_target = is_dark ? 0.0f : 1.0f;
                    if (std::abs(next_target - target_light_) > 0.1f) {
                        target_light_ = next_target;
                        if (finn::ui::FinnThemeManager::instance().reducedMotion()) {
                            light_anim_ = next_target;
                            light_flash_ = 0.0f;
                            light_phase_ = 1.0f;
                            raster_dirty_ = true;
                            update();
                            return;
                        }
                        light_flash_ = 1.0f;
                        light_phase_ = 0.0f;
                    }
                    raster_dirty_ = true;
                    if (isVisible()) {
                        ensureAnimating();
                    }
                });
    }

protected:
    void hideEvent(QHideEvent* event) override {
        timer_.stop();
        QWidget::hideEvent(event);
    }

    void resizeEvent(QResizeEvent* event) override {
        QWidget::resizeEvent(event);
        ensureBackingBuffer();
        raster_dirty_ = true;
    }

    void paintEvent(QPaintEvent*) override {
        ensureBackingBuffer();
        const int W = frame_img_.width();
        const int H = frame_img_.height();
        if (W <= 0 || H <= 0) return;

        // Effective illumination with filament ignition bloom on turn-on and warm afterglow on turn-off
        const float bloom = (target_light_ > 0.5f)
            ? light_flash_ * (0.28f - 0.12f * std::sin(light_phase_))
            : light_flash_ * 0.10f;
        const float t_lit = std::clamp(light_anim_ + bloom, 0.0f, 1.30f);
        const float t_surf = std::min(1.18f, t_lit);
        const float aspect = static_cast<float>(W) / std::max(1, H);
        QMatrix4x4 proj;
        proj.perspective(38.0f, aspect, 0.1f, 30.0f);

        const QVector3D cam_pos_q(0.0f, 3.85f, 7.60f);
        QMatrix4x4 view;
        view.lookAt(cam_pos_q, QVector3D(0.0f, 3.80f, 0.0f), QVector3D(0.0f, 1.0f, 0.0f));
        const QMatrix4x4 vp = proj * view;

        const float deg = 57.2958f;
        QMatrix4x4 swing;
        swing.translate(0.0f, 6.60f, 0.0f);
        swing.rotate(angle_z_ * deg, 0.0f, 0.0f, 1.0f);
        swing.rotate(angle_x_ * deg, 1.0f, 0.0f, 0.0f);
        swing.translate(0.0f, -6.60f - pull_y_, 0.0f);
        swing.translate(0.0f, 3.88f, 0.0f);
        swing.rotate(head_angle_z_ * deg, 0.0f, 0.0f, 1.0f);
        swing.rotate(head_angle_x_ * deg, 1.0f, 0.0f, 0.0f);
        swing.translate(0.0f, -3.88f, 0.0f);

        const QVector3D cord_p0(0.0f, 6.60f, 0.0f);
        const QVector3D cord_p3 = swing.map(QVector3D(0.0f, 3.88f, 0.0f));
        const QVector3D lamp_up = swing.mapVector(QVector3D(0.0f, 1.0f, 0.0f)).normalized();
        const QVector3D bulb_world_q = swing.map(QVector3D(0.0f, 3.05f, 0.0f));
        const QVector3D lamp_down_q = (-lamp_up).normalized();

        if (raster_dirty_) {
            rasterizeLamp(W, H, vp, swing, cam_pos_q, cord_p0, cord_p3, lamp_up,
                          bulb_world_q, lamp_down_q, t_lit, t_surf);
            raster_dirty_ = false;
        }

        // Paint atmospheric backdrop & shadows in logical widget coordinates
        const qreal lw = width();
        const qreal lh = height();
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);
        p.setRenderHint(QPainter::SmoothPixmapTransform, true);

        const QVector4D bclip = vp * QVector4D(bulb_world_q, 1.0f);
        const float binv_w = (std::abs(bclip.w()) > 1e-5f) ? (1.0f / bclip.w()) : 1.0f;
        const qreal bx = (bclip.x() * binv_w * 0.5 + 0.75) * lw;
        const qreal by = (0.5 - bclip.y() * binv_w * 0.5) * lh;

        const QVector3D beam_target = bulb_world_q + lamp_down_q * 2.5f;
        const QVector4D beam_clip = vp * QVector4D(beam_target, 1.0f);
        const float beam_inv_w = (std::abs(beam_clip.w()) > 1e-5f) ? (1.0f / beam_clip.w()) : 1.0f;
        const qreal btx = (beam_clip.x() * beam_inv_w * 0.5 + 0.75) * lw;
        const qreal bty = (0.5 - beam_clip.y() * beam_inv_w * 0.5) * lh;
        const qreal dir_dx = btx - bx;
        const qreal raw_dy = bty - by;
        const qreal beam_angle_deg =
            (std::hypot(dir_dx, raw_dy) > 1e-4)
                ? (std::atan2(raw_dy, dir_dx) * (180.0 / 3.14159265358979323846) - 90.0)
                : 0.0;
        const qreal floor_y = lh * 0.975;
        const qreal floor_dy = std::max<qreal>(45.0, raw_dy);
        const qreal floor_bx = std::clamp(bx + (dir_dx / floor_dy) * (floor_y - by),
                                          -lw * 0.5, lw * 1.5);
        const float floor_vis = static_cast<float>(std::clamp((raw_dy - 12.0) / 55.0, 0.0, 1.0));

        const float lit_backdrop = std::clamp(t_lit, 0.0f, 1.0f);
        if (lit_backdrop > 0.01f) {
            QLinearGradient wall_grad(0.0, 0.0, 0.0, lh);
            const int horizon_a = qRound(10.0 * lit_backdrop);
            const int floor_a = qRound(26.0 * lit_backdrop);
            wall_grad.setColorAt(0.0, QColor(0, 0, 0, 0));
            wall_grad.setColorAt(0.76, QColor(0, 0, 0, 0));
            wall_grad.setColorAt(0.90, QColor(0, 0, 0, horizon_a));
            wall_grad.setColorAt(1.0, QColor(0, 0, 0, floor_a));
            p.fillRect(rect(), wall_grad);
        }

        // Dark Mode (unlit): cool moonlight halo + ground pool via cached sprites
        const float dark_amt = 1.0f - lit_backdrop;
        if (dark_amt > 0.01f) {
            p.save();
            p.setOpacity(dark_amt);
            p.drawImage(QRectF(bx - 414.0, (by - 45.0) - 396.0, 828.0, 792.0), sprite_moon_wall_);
            if (floor_vis > 0.01f) {
                p.setOpacity(dark_amt * floor_vis);
                p.drawImage(QRectF(floor_bx - 348.5, floor_y - 44.2, 697.0, 88.4), sprite_moon_floor_);
            }
            p.restore();
        }

        // Warm plaster wall wash + directional cone + floor light pool via cached sprites
        if (t_lit > 0.01f) {
            const qreal lit_op = std::clamp<qreal>(t_lit, 0.0, 1.0);
            p.save();
            p.setOpacity(lit_op);
            p.drawImage(QRectF(bx - 475.0, (by - 55.0) - 437.0, 950.0, 874.0), sprite_wall_bounce_);

            p.save();
            p.translate(bx, by + 6.0);
            p.rotate(beam_angle_deg);
            struct BeamLobe { qreal cy; qreal rx; qreal ry; qreal op; };
            const BeamLobe lobes[] = {
                {110.0, 175.0, 155.0, 1.00},
                {255.0, 330.0, 290.0, 0.62},
                {410.0, 465.0, 365.0, 0.31},
            };
            for (const auto& lobe : lobes) {
                p.setOpacity(lit_op * lobe.op);
                p.drawImage(QRectF(-lobe.rx, lobe.cy - lobe.ry, lobe.rx * 2.0, lobe.ry * 2.0),
                            sprite_beam_lobe_);
            }
            p.restore();

            p.setOpacity(lit_op);
            p.drawImage(QRectF(floor_bx - 367.5, floor_y - 49.0, 735.0, 98.0), sprite_floor_glow_);
            p.restore();
        }

        // Ultra-soft warm taupe-umber architectural shadows (Light Mode) via cached sprites
        if (lit_backdrop > 0.01f) {
            const QVector4D tclip = vp * QVector4D(cord_p0, 1.0f);
            const float tinv_w = (std::abs(tclip.w()) > 1e-5f) ? (1.0f / tclip.w()) : 1.0f;
            const qreal cx_top = (tclip.x() * tinv_w * 0.5 + 0.75) * lw - 24.0;

            const QVector3D shade_world = swing.map(QVector3D(0.0f, 3.45f, 0.0f));
            const QVector4D sclip = vp * QVector4D(shade_world, 1.0f);
            const float sinv_w = (std::abs(sclip.w()) > 1e-5f) ? (1.0f / sclip.w()) : 1.0f;
            const qreal sh_x = (sclip.x() * sinv_w * 0.5 + 0.75) * lw - 32.0;
            const qreal sh_y = (0.5 - sclip.y() * sinv_w * 0.5) * lh + 46.0;

            p.save();
            p.setOpacity(lit_backdrop);

            // Ultra-soft Gaussian cord shadow via pre-rendered horizontal bell-curve sprite
            {
                const QPointF p0(cx_top, 0.0);
                const QPointF p1(sh_x, sh_y - 36.0);
                const qreal dx = p1.x() - p0.x();
                const qreal dy = p1.y() - p0.y();
                const qreal seg_len = std::hypot(dx, dy);
                if (seg_len > 1.0) {
                    const qreal ang_deg = std::atan2(dy, dx) * (180.0 / 3.14159265358979323846) - 90.0;
                    p.save();
                    p.translate(p0);
                    p.rotate(ang_deg);
                    p.drawImage(QRectF(-125.0, -24.0, 250.0, seg_len + 48.0), sprite_cord_shadow_);
                    p.restore();
                }
            }

            p.save();
            p.translate(sh_x - 10.0, sh_y + 14.0);
            p.rotate(-(angle_z_ + head_angle_z_) * 57.2958 * 0.5 - 12.0);
            p.drawImage(QRectF(-561.0, -435.2, 1122.0, 870.4), sprite_wall_shadow_);
            p.restore();

            p.drawImage(QRectF((sh_x + 4.0) - 713.0, lh * 0.985 - 105.4, 1426.0, 210.8),
                        sprite_ground_shadow_);
            p.restore();
        }

        // Warm directional aperture glow below the shade opening when lit
        if (t_lit > 0.01f) {
            const qreal halo_r = 125.0 + 42.0 * light_flash_ * (target_light_ > 0.5f ? 1.0 : -0.35);
            p.save();
            p.setOpacity(std::clamp<qreal>(t_lit, 0.0, 1.0));
            p.translate(bx, by + 26.0);
            p.rotate(beam_angle_deg);
            p.scale(1.05, 0.85);
            p.drawImage(QRectF(-halo_r, 18.0 - halo_r, halo_r * 2.0, halo_r * 2.0), sprite_halo_);
            p.restore();
        }

        // Blit ONLY the tight non-empty bounding box of the full-resolution lamp!
        if (lamp_max_x_ >= lamp_min_x_ && lamp_max_y_ >= lamp_min_y_) {
            const QRect src_r(lamp_min_x_, lamp_min_y_,
                              lamp_max_x_ - lamp_min_x_ + 1,
                              lamp_max_y_ - lamp_min_y_ + 1);
            const qreal inv_dpr = 1.0 / raster_dpr_;
            const QRectF dst_r(src_r.x() * inv_dpr, src_r.y() * inv_dpr,
                               src_r.width() * inv_dpr, src_r.height() * inv_dpr);
            p.drawImage(dst_r, frame_img_, QRectF(src_r));
        }
    }

    float cursorSwingAngle(const QPointF& pos) const {
        const float W = static_cast<float>(std::max(1, width()));
        const float H = static_cast<float>(std::max(1, height()));
        const float aspect = W / H;
        const float half_h = 7.60f * std::tan(19.0f * 3.14159265f / 180.0f);
        const float half_w = half_h * aspect;
        const float wx = (static_cast<float>(pos.x()) / W - 0.75f) * 2.0f * half_w;
        const float wy = 3.825f + (0.5f - static_cast<float>(pos.y()) / H) * 2.0f * half_h;
        const float dy = std::max(0.35f, 6.60f - wy);
        return std::atan2(wx, dy);
    }

    void mousePressEvent(QMouseEvent* event) override {
        if (event->button() == Qt::LeftButton && event->pos().x() >= width() * 0.40) {
            dragging_ = true;
            toggled_on_drag_ = false;
            press_pos_ = event->pos();
            last_pos_ = event->pos();
            drag_angle_offset_ = angle_z_ - cursorSwingAngle(event->position());
            setCursor(Qt::ClosedHandCursor);
            ensureAnimating();
        }
    }

    void mouseMoveEvent(QMouseEvent* event) override {
        if (!dragging_) return;
        const QPoint delta = event->pos() - last_pos_;
        last_pos_ = event->pos();

        const float dy = static_cast<float>(event->pos().y() - press_pos_.y());
        pull_y_ = std::clamp(dy / 220.0f, 0.0f, 0.60f);
        pull_vel_y_ = 0.0f;

        const float prev_angle = angle_z_;
        angle_z_ = std::clamp(cursorSwingAngle(event->position()) + drag_angle_offset_,
                              -1.42f, 1.42f);
        const float d_ang = angle_z_ - prev_angle;
        vel_z_ = std::clamp(vel_z_ * 0.4f + d_ang * 26.0f, -3.5f, 3.5f);
        wire_bow_vel_z_ = std::clamp(wire_bow_vel_z_ - static_cast<float>(delta.x()) * 0.015f, -2.5f, 2.5f);
        wire_bow_z_ = std::clamp(wire_bow_z_ - static_cast<float>(delta.x()) * 0.0016f, -0.45f, 0.45f);

        if (!toggled_on_drag_ && pull_y_ >= 0.24f) {
            toggled_on_drag_ = true;
            toggleThemeWithRecoil();
        }
        raster_dirty_ = true;
        ensureAnimating();
    }

    void mouseReleaseEvent(QMouseEvent* event) override {
        if (event->button() == Qt::LeftButton && dragging_) {
            dragging_ = false;
            setCursor(Qt::OpenHandCursor);
            const QPoint total = event->pos() - press_pos_;
            if (!toggled_on_drag_ && total.manhattanLength() < 8) {
                pull_vel_y_ = 1.9f;
                vel_z_ += 0.35f;
                wire_bow_vel_z_ -= 0.45f;
            } else {
                pull_vel_y_ = -2.2f;
            }
            raster_dirty_ = true;
            ensureAnimating();
        }
    }

signals:
    void themeToggled(bool dark);

private:
    struct XformVert {
        lamp_math::Vec3 wp;
        lamp_math::Vec3 wn;
        float sx, sy, sz;
    };

    void initAtmosphericSprites() {
        using lamp_math::make_radial_sprite;
        sprite_moon_wall_ = make_radial_sprite(128, {
            {0.0, QColor(36, 46, 70, 54)},
            {0.45, QColor(24, 32, 50, 28)},
            {1.0, QColor(14, 18, 28, 0)},
        });
        sprite_moon_floor_ = make_radial_sprite(128, {
            {0.0, QColor(38, 48, 72, 38)},
            {0.60, QColor(22, 28, 44, 14)},
            {1.0, QColor(0, 0, 0, 0)},
        });
        sprite_wall_bounce_ = make_radial_sprite(128, {
            {0.0, QColor(255, 224, 182, 68)},
            {0.32, QColor(250, 214, 170, 44)},
            {0.65, QColor(242, 204, 162, 18)},
            {1.0, QColor(235, 198, 158, 0)},
        });
        sprite_beam_lobe_ = make_radial_sprite(128, {
            {0.0, QColor(255, 222, 168, 52)},
            {0.35, QColor(252, 214, 156, 31)},
            {0.70, QColor(246, 204, 142, 10)},
            {1.0, QColor(240, 196, 134, 0)},
        });
        sprite_floor_glow_ = make_radial_sprite(128, {
            {0.0, QColor(255, 222, 172, 56)},
            {0.55, QColor(250, 210, 148, 22)},
            {1.0, QColor(242, 198, 134, 0)},
        });
        sprite_wall_shadow_ = make_radial_sprite(128, {
            {0.0, QColor(52, 40, 30, 34)},
            {0.28, QColor(56, 44, 34, 21)},
            {0.56, QColor(62, 48, 38, 9)},
            {0.82, QColor(68, 54, 42, 2)},
            {1.0, QColor(68, 54, 42, 0)},
        });
        sprite_ground_shadow_ = make_radial_sprite(128, {
            {0.0, QColor(44, 34, 24, 30)},
            {0.45, QColor(48, 38, 28, 13)},
            {0.78, QColor(54, 44, 34, 4)},
            {1.0, QColor(54, 44, 34, 0)},
        });
        sprite_halo_ = make_radial_sprite(128, {
            {0.0, QColor(255, 224, 150, 125)},
            {0.45, QColor(255, 210, 120, 48)},
            {1.0, QColor(255, 200, 100, 0)},
        });
        // Smooth Gaussian horizontal-falloff sprite for the diffused cord shadow
        sprite_cord_shadow_ = QImage(64, 4, QImage::Format_ARGB32_Premultiplied);
        sprite_cord_shadow_.fill(Qt::transparent);
        {
            QPainter cp(&sprite_cord_shadow_);
            QLinearGradient cg(0.0, 0.0, 64.0, 0.0);
            cg.setColorAt(0.00, QColor(52, 40, 30, 0));
            cg.setColorAt(0.22, QColor(52, 40, 30, 4));
            cg.setColorAt(0.38, QColor(52, 40, 30, 10));
            cg.setColorAt(0.50, QColor(52, 40, 30, 15));
            cg.setColorAt(0.62, QColor(52, 40, 30, 10));
            cg.setColorAt(0.78, QColor(52, 40, 30, 4));
            cg.setColorAt(1.00, QColor(52, 40, 30, 0));
            cp.fillRect(sprite_cord_shadow_.rect(), cg);
        }
    }

    void ensureBackingBuffer() {
        const qreal dpr = std::clamp<qreal>(devicePixelRatioF(), 1.0, 2.0);
        const int rw = std::clamp(qRound(width() * dpr), 1, 2560);
        const int rh = std::clamp(qRound(height() * dpr), 1, 1664);
        if (frame_img_.width() != rw || frame_img_.height() != rh ||
            std::abs(raster_dpr_ - dpr) > 0.01) {
            raster_dpr_ = dpr;
            frame_img_ = QImage(rw, rh, QImage::Format_ARGB32_Premultiplied);
            frame_img_.fill(Qt::transparent);
            zbuf_.assign(static_cast<size_t>(rw) * static_cast<size_t>(rh), 1e9f);
            lamp_min_x_ = rw;
            lamp_min_y_ = rh;
            lamp_max_x_ = -1;
            lamp_max_y_ = -1;
            raster_dirty_ = true;
        }
    }

    void rasterizeLamp(int W, int H,
                       const QMatrix4x4& vp,
                       const QMatrix4x4& swing,
                       const QVector3D& cam_pos_q,
                       const QVector3D& cord_p0,
                       const QVector3D& cord_p3,
                       const QVector3D& lamp_up,
                       const QVector3D& bulb_world_q,
                       const QVector3D& lamp_down_q,
                       float t_lit,
                       float t_surf) {
        using namespace lamp_math;

        // Clear ONLY the tight dirty bounding box from the previous frame!
        if (lamp_max_x_ >= lamp_min_x_ && lamp_max_y_ >= lamp_min_y_) {
            const int cx0 = std::max(0, lamp_min_x_ - 1);
            const int cy0 = std::max(0, lamp_min_y_ - 1);
            const int cx1 = std::min(W - 1, lamp_max_x_ + 1);
            const int cy1 = std::min(H - 1, lamp_max_y_ + 1);
            const int span = cx1 - cx0 + 1;
            for (int y = cy0; y <= cy1; ++y) {
                QRgb* row = reinterpret_cast<QRgb*>(frame_img_.scanLine(y)) + cx0;
                std::memset(row, 0, static_cast<size_t>(span) * sizeof(QRgb));
                float* zrow = zbuf_.data() + static_cast<size_t>(y) * static_cast<size_t>(W) + cx0;
                std::fill_n(zrow, span, 1e9f);
            }
        }

        int cur_min_x = W;
        int cur_min_y = H;
        int cur_max_x = -1;
        int cur_max_y = -1;

        const float cord_len = std::max(0.5f, (cord_p3 - cord_p0).length());
        const QVector3D cord_p1(cord_p3.x() * 0.14f + wire_bow_z_ * 0.18f,
                                6.60f - cord_len * 0.34f,
                                cord_p3.z() * 0.14f);
        const QVector3D cord_p2 = cord_p3 + lamp_up * (cord_len * 0.34f)
                                + QVector3D(wire_bow_z_ * 0.12f, 0.0f, 0.0f);

        auto eval_cord = [&](float t) -> QVector3D {
            const float u = 1.0f - t;
            return (u * u * u) * cord_p0
                 + (3.0f * u * u * t) * cord_p1
                 + (3.0f * u * t * t) * cord_p2
                 + (t * t * t) * cord_p3;
        };
        auto eval_cord_tan = [&](float t) -> QVector3D {
            const float u = 1.0f - t;
            QVector3D d = (3.0f * u * u) * (cord_p1 - cord_p0)
                        + (6.0f * u * t) * (cord_p2 - cord_p1)
                        + (3.0f * t * t) * (cord_p3 - cord_p2);
            return d.lengthSquared() > 1e-6f ? d.normalized() : QVector3D(0.0f, -1.0f, 0.0f);
        };

        const Vec3 cam_pos{cam_pos_q.x(), cam_pos_q.y(), cam_pos_q.z()};
        const Vec3 bulb_world{bulb_world_q.x(), bulb_world_q.y(), bulb_world_q.z()};
        const Vec3 neck_world{cord_p3.x(), cord_p3.y(), cord_p3.z()};
        const Vec3 lamp_down{lamp_down_q.x(), lamp_down_q.y(), lamp_down_q.z()};
        const Vec3 key_dir = normalize({0.45f, 0.85f, 0.55f});
        const Vec3 fill_dir = normalize({-0.65f, 0.35f, 0.45f});

        const float lit_mix = std::clamp(t_lit, 0.0f, 1.0f);
        const float dark_mix = 1.0f - lit_mix;
        const float bl = std::min(1.0f, t_surf);
        const float flash_warm = light_flash_ * (1.0f - target_light_);

        auto soft_tonemap = [](float v) {
            return v / (1.0f + 0.22f * std::max(0.0f, v - 0.85f));
        };

        auto shade_pixel = [&](GlbSubMesh::Role role, const Vec3& base_col,
                               const Vec3& wp, const Vec3& wn,
                               float& r, float& g, float& b, float& a) {
            const Vec3 V = normalize(cam_pos - wp);
            Vec3 N = (role == GlbSubMesh::Role::Bulb)
                ? normalize(wp - bulb_world)
                : normalize(wn);

            if (role == GlbSubMesh::Role::Bulb) {
                const float ndv = std::max(0.0f, dot(N, V));
                const float core = ndv * ndv;
                const float edge_fresnel = (1.0f - ndv) * (1.0f - ndv);
                const Vec3 H_key = normalize(key_dir + V);
                const float ndh_key = std::max(0.0f, dot(N, H_key));
                const float glass_spec = pow28(ndh_key) * 0.38f;

                const float unlit_r = soft_tonemap(0.11f + 0.055f * core + 0.20f * edge_fresnel + glass_spec * 0.72f);
                const float unlit_g = soft_tonemap(0.115f + 0.06f * core + 0.21f * edge_fresnel + glass_spec * 0.74f);
                const float unlit_b = soft_tonemap(0.135f + 0.065f * core + 0.24f * edge_fresnel + glass_spec * 0.80f);
                const float unlit_a = 0.92f + 0.07f * edge_fresnel;

                const float lit_r = soft_tonemap(1.03f + glass_spec * 0.08f);
                const float lit_g = soft_tonemap(0.92f + 0.08f * core + 0.04f * edge_fresnel - 0.08f * flash_warm + glass_spec * 0.10f);
                const float lit_b = soft_tonemap(0.77f + 0.19f * core + 0.08f * edge_fresnel - 0.16f * flash_warm + glass_spec * 0.14f);
                const float lit_a = 0.96f + 0.04f * core;

                r = unlit_r * (1.0f - bl) + lit_r * bl;
                g = unlit_g * (1.0f - bl) + lit_g * bl;
                b = unlit_b * (1.0f - bl) + lit_b * bl;
                a = unlit_a * (1.0f - bl) + lit_a * bl;
                return;
            }

            if (role == GlbSubMesh::Role::Cord) {
                const float ndv = std::max(0.0f, dot(N, V));
                const float fresnel = pow3(1.0f - ndv);
                const Vec3 H_key = normalize(key_dir + V);
                const float ndh_key = std::max(0.0f, dot(N, H_key));

                const Vec3 dneck = wp - neck_world;
                const float neck_dist = std::sqrt(len_sq(dneck));
                const float brass_blend = 1.0f - std::clamp((neck_dist - 0.14f) / 0.13f, 0.0f, 1.0f);
                const float diff_key = std::max(0.0f, dot(N, key_dir));
                const float cord_spec = pow28(ndh_key) * 0.22f;
                const float brass_spec = pow32(ndh_key) * (0.34f + 0.22f * lit_mix);

                // Woven dark-bronze fabric cord with subtle diagonal thread sheen
                const float thread_pat = 0.014f * fast_sin(wp.y * 95.0f + wp.x * 42.0f);
                const float c_base = 0.12f + 0.11f * diff_key + (0.05f + 0.09f * dark_mix) * fresnel + cord_spec * 0.55f + thread_pat;
                const float cr = c_base * (0.94f + 0.10f * lit_mix);
                const float cg = c_base * (0.96f + 0.02f * lit_mix);
                const float cb = c_base * (1.06f - 0.16f * lit_mix);

                // Machined brushed antique brass collar (#CFA65E)
                const float b_lit = (0.25f + 0.19f * lit_mix) + (0.36f + 0.15f * lit_mix) * diff_key + 0.24f * fresnel;
                const float br = soft_tonemap(0.79f * b_lit + brass_spec * 0.98f);
                const float bg = soft_tonemap(0.62f * b_lit + brass_spec * 0.82f);
                const float bb = soft_tonemap(0.36f * b_lit + brass_spec * 0.46f);

                r = cr * (1.0f - brass_blend) + br * brass_blend;
                g = cg * (1.0f - brass_blend) + bg * brass_blend;
                b = cb * (1.0f - brass_blend) + bb * brass_blend;
                a = 1.0f;
                return;
            }

            // Shade: distinguish outer linen surface vs luminous inner shade cavity!
            float raw_ndv = dot(N, V);
            const bool is_inner = (raw_ndv < 0.0f);
            if (is_inner) {
                N = {-N.x, -N.y, -N.z};
                raw_ndv = -raw_ndv;
            }
            const float ndv = std::max(0.0f, raw_ndv);
            const float fresnel = pow3(1.0f - ndv);
            const Vec3 H_key = normalize(key_dir + V);
            const float ndh_key = std::max(0.0f, dot(N, H_key));

            const Vec3 to_bulb = bulb_world - wp;
            const float dist2 = std::max(0.0025f, len_sq(to_bulb));
            const float inv_dist = 1.0f / std::sqrt(dist2);
            const Vec3 L = to_bulb * inv_dist;
            const float atten = 1.0f / (1.0f + 0.30f * dist2);

            if (is_inner) {
                // Warm incandescent inner shade cavity when lit; deep velvet shadow when off
                const float inner_bounce = std::max(0.15f, dot(N, L)) * atten * t_lit;
                const float rim_glow = (0.35f + 0.65f * ndv) * atten * t_lit;
                const float dark_inner = 0.05f + 0.06f * ndv;
                r = soft_tonemap(dark_inner * dark_mix + (0.78f * rim_glow + 0.58f * inner_bounce));
                g = soft_tonemap(dark_inner * 1.05f * dark_mix + (0.61f * rim_glow + 0.44f * inner_bounce));
                b = soft_tonemap(dark_inner * 1.18f * dark_mix + (0.38f * rim_glow + 0.24f * inner_bounce));
                a = 1.0f;
                return;
            }

            const float diff_key = std::max(0.0f, dot(N, key_dir));
            const float wrap_key = std::max(0.0f, (dot(N, key_dir) + 0.50f) / 1.50f);
            const float diff_fill = std::max(0.0f, dot(N, fill_dir));

            const float spot_cos = dot({-L.x, -L.y, -L.z}, lamp_down);
            const float cone_u = std::clamp((spot_cos - 0.02f) / 0.68f, 0.0f, 1.0f);
            const float spot_cone = cone_u * cone_u * (3.0f - 2.0f * cone_u);
            const float diff_bulb = std::max(0.0f, dot(N, L)) * spot_cone;

            // Smooth subsurface linen glow + subtle collar ambient occlusion
            const float linen_sss = ndv * (1.0f / (1.0f + 0.36f * dist2)) * t_lit;
            const float weave_ang = fast_atan2(wp.x - neck_world.x, wp.z - neck_world.z);
            const float weave = (0.014f * fast_sin(weave_ang * 140.0f) +
                                 0.007f * fast_sin(weave_ang * 310.0f + wp.y * 14.0f)) *
                                (0.45f + 0.55f * lit_mix);

            // Subtle ambient occlusion directly under the brass collar
            const float neck_d2 = len_sq(wp - neck_world);
            const float collar_ao = 0.88f + 0.12f * std::clamp(neck_d2 * 4.0f, 0.0f, 1.0f);

            const float spec = pow7(ndh_key) * (0.055f + 0.045f * dark_mix);

            const float up_fac = N.y * 0.5f + 0.5f;
            const float amb_r = ((0.09f + 0.53f * lit_mix) + (0.03f + 0.02f * lit_mix) * up_fac) * collar_ao;
            const float amb_g = ((0.095f + 0.495f * lit_mix) + (0.032f + 0.018f * lit_mix) * up_fac) * collar_ao;
            const float amb_b = ((0.11f + 0.41f * lit_mix) + (0.04f + 0.02f * lit_mix) * up_fac) * collar_ao;

            const float key_term = diff_key * (0.24f + 0.06f * dark_mix) + wrap_key * (0.22f * lit_mix + 0.12f * dark_mix);
            const float key_r = (0.26f * lit_mix + 0.22f * dark_mix) * key_term + (0.12f * lit_mix + 0.07f * dark_mix) * diff_fill;
            const float key_g = (0.25f * lit_mix + 0.23f * dark_mix) * key_term + (0.12f * lit_mix + 0.075f * dark_mix) * diff_fill;
            const float key_b = (0.24f * lit_mix + 0.26f * dark_mix) * key_term + (0.13f * lit_mix + 0.09f * dark_mix) * diff_fill;

            const float bulb_f = diff_bulb * atten * t_lit;
            const float rim_r = fresnel * (0.11f * lit_mix + 0.16f * dark_mix);
            const float rim_g = fresnel * (0.11f * lit_mix + 0.17f * dark_mix);
            const float rim_b = fresnel * (0.115f * lit_mix + 0.21f * dark_mix);

            r = soft_tonemap(base_col.x * (amb_r + key_r + 0.65f * bulb_f + weave) + 0.35f * linen_sss + spec + rim_r);
            g = soft_tonemap(base_col.y * (amb_g + key_g + 0.54f * bulb_f + weave) + 0.23f * linen_sss + spec * 0.96f + rim_g);
            b = soft_tonemap(base_col.z * (amb_b + key_b + 0.36f * bulb_f + weave) + 0.09f * linen_sss + spec * 0.92f + rim_b);
            a = 1.0f;
        };

        auto rasterize_mesh = [&](const GlbSubMesh& m, bool cull_backface) {
            if (m.role == GlbSubMesh::Role::GlowPlane) return;
            const QMatrix4x4 model = swing * m.model_matrix;
            const Vec3 base_col{m.base_color.x(), m.base_color.y(), m.base_color.z()};

            xform_scratch_.resize(m.vertices.size());
            for (size_t i = 0; i < m.vertices.size(); ++i) {
                const auto& gv = m.vertices[i];
                QVector3D wp_q;
                QVector3D wn_q;
                if (m.role == GlbSubMesh::Role::Cord) {
                    const float t = std::clamp((6.05f - gv.py) / 2.10f, 0.0f, 1.0f);
                    const QVector3D c = eval_cord(t);
                    const QVector3D tan = eval_cord_tan(t);
                    const QVector3D fwd(0.0f, 0.0f, 1.0f);
                    const QVector3D right = QVector3D::crossProduct(fwd, tan).normalized();
                    const QVector3D binorm = QVector3D::crossProduct(tan, right).normalized();
                    wp_q = c + right * gv.px + binorm * gv.pz;
                    wn_q = (right * gv.nx + binorm * gv.nz).normalized();
                } else {
                    wp_q = model.map(QVector3D(gv.px, gv.py, gv.pz));
                    wn_q = model.mapVector(QVector3D(gv.nx, gv.ny, gv.nz)).normalized();
                }
                const QVector4D clip = vp * QVector4D(wp_q, 1.0f);
                const float inv_w = (std::abs(clip.w()) > 1e-5f) ? (1.0f / clip.w()) : 1.0f;
                const float ndc_x = clip.x() * inv_w;
                const float ndc_y = clip.y() * inv_w;
                const float ndc_z = clip.z() * inv_w;
                xform_scratch_[i] = {
                    {wp_q.x(), wp_q.y(), wp_q.z()},
                    {wn_q.x(), wn_q.y(), wn_q.z()},
                    (ndc_x * 0.5f + 0.75f) * W,
                    (0.5f - ndc_y * 0.5f) * H,
                    ndc_z};
            }

            const size_t icount = m.indices.size();
            for (size_t i = 0; i + 2 < icount; i += 3) {
                const auto& v0 = xform_scratch_[m.indices[i]];
                const auto& v1 = xform_scratch_[m.indices[i + 1]];
                const auto& v2 = xform_scratch_[m.indices[i + 2]];

                const float area = (v2.sx - v0.sx) * (v1.sy - v0.sy) -
                                   (v2.sy - v0.sy) * (v1.sx - v0.sx);
                if (std::abs(area) < 1e-4f) continue;

                // Backface culling for closed solid meshes (Cord, Bulb)
                if (cull_backface) {
                    const Vec3 tri_n = v0.wn + v1.wn + v2.wn;
                    const Vec3 to_cam = cam_pos - v0.wp;
                    if (dot(tri_n, to_cam) < -0.15f) continue;
                }

                const int min_x = std::max(0, static_cast<int>(std::floor(std::min({v0.sx, v1.sx, v2.sx}))));
                const int max_x = std::min(W - 1, static_cast<int>(std::ceil(std::max({v0.sx, v1.sx, v2.sx}))));
                const int min_y = std::max(0, static_cast<int>(std::floor(std::min({v0.sy, v1.sy, v2.sy}))));
                const int max_y = std::min(H - 1, static_cast<int>(std::ceil(std::max({v0.sy, v1.sy, v2.sy}))));
                if (min_x > max_x || min_y > max_y) continue;

                cur_min_x = std::min(cur_min_x, min_x);
                cur_max_x = std::max(cur_max_x, max_x);
                cur_min_y = std::min(cur_min_y, min_y);
                cur_max_y = std::max(cur_max_y, max_y);

                const float inv_area = 1.0f / area;

                // Incremental barycentric edge stepping: zero edge multiplies inside x-loop
                const float dw0_dx = (v2.sy - v1.sy) * inv_area;
                const float dw1_dx = (v0.sy - v2.sy) * inv_area;
                const float dw2_dx = (v1.sy - v0.sy) * inv_area;

                const float dw0_dy = (v1.sx - v2.sx) * inv_area;
                const float dw1_dy = (v2.sx - v0.sx) * inv_area;
                const float dw2_dy = (v0.sx - v1.sx) * inv_area;

                const float start_px = static_cast<float>(min_x) + 0.5f;
                const float start_py = static_cast<float>(min_y) + 0.5f;
                float row_w0 = ((start_px - v1.sx) * (v2.sy - v1.sy) - (start_py - v1.sy) * (v2.sx - v1.sx)) * inv_area;
                float row_w1 = ((start_px - v2.sx) * (v0.sy - v2.sy) - (start_py - v2.sy) * (v0.sx - v2.sx)) * inv_area;
                float row_w2 = ((start_px - v0.sx) * (v1.sy - v0.sy) - (start_py - v0.sy) * (v1.sx - v0.sx)) * inv_area;

                const float dz_dx = dw0_dx * v0.sz + dw1_dx * v1.sz + dw2_dx * v2.sz;

                for (int y = min_y; y <= max_y; ++y) {
                    QRgb* row = reinterpret_cast<QRgb*>(frame_img_.scanLine(y));
                    float* zrow = zbuf_.data() + static_cast<size_t>(y) * static_cast<size_t>(W);
                    float w0 = row_w0;
                    float w1 = row_w1;
                    float w2 = row_w2;
                    float z = w0 * v0.sz + w1 * v1.sz + w2 * v2.sz;
                    bool entered = false;

                    for (int x = min_x; x <= max_x; ++x, w0 += dw0_dx, w1 += dw1_dx, w2 += dw2_dx, z += dz_dx) {
                        if (w0 < 0.0f || w1 < 0.0f || w2 < 0.0f) {
                            if (entered) break;  // Convex triangle: once we exit the span, done with row
                            continue;
                        }
                        entered = true;
                        if (z >= zrow[x]) continue;
                        zrow[x] = z;

                        const Vec3 wp{
                            v0.wp.x * w0 + v1.wp.x * w1 + v2.wp.x * w2,
                            v0.wp.y * w0 + v1.wp.y * w1 + v2.wp.y * w2,
                            v0.wp.z * w0 + v1.wp.z * w1 + v2.wp.z * w2};
                        const Vec3 wn{
                            v0.wn.x * w0 + v1.wn.x * w1 + v2.wn.x * w2,
                            v0.wn.y * w0 + v1.wn.y * w1 + v2.wn.y * w2,
                            v0.wn.z * w0 + v1.wn.z * w1 + v2.wn.z * w2};

                        float r = 0.0f, g = 0.0f, b = 0.0f, a = 1.0f;
                        shade_pixel(m.role, base_col, wp, wn, r, g, b, a);

                        const int ir = std::clamp(static_cast<int>(r * 255.0f + 0.5f), 0, 255);
                        const int ig = std::clamp(static_cast<int>(g * 255.0f + 0.5f), 0, 255);
                        const int ib = std::clamp(static_cast<int>(b * 255.0f + 0.5f), 0, 255);
                        const int ia = std::clamp(static_cast<int>(a * 255.0f + 0.5f), 0, 255);
                        if (ia >= 250) {
                            row[x] = 0xff000000u | (static_cast<uint32_t>(ir) << 16) |
                                     (static_cast<uint32_t>(ig) << 8) | static_cast<uint32_t>(ib);
                        } else if (ia > 0) {
                            const QRgb dst = row[x];
                            const int inv_a = 255 - ia;
                            const int out_r = (ir * ia + qRed(dst) * inv_a) / 255;
                            const int out_g = (ig * ia + qGreen(dst) * inv_a) / 255;
                            const int out_b = (ib * ia + qBlue(dst) * inv_a) / 255;
                            const int out_a = ia + (qAlpha(dst) * inv_a) / 255;
                            row[x] = qRgba(out_r, out_g, out_b, out_a);
                        }
                    }

                    row_w0 += dw0_dy;
                    row_w1 += dw1_dy;
                    row_w2 += dw2_dy;
                }
            }
        };

        for (const auto& m : meshes_) {
            if (m.role == GlbSubMesh::Role::Shade) {
                rasterize_mesh(m, false);
            } else if (m.role == GlbSubMesh::Role::Cord) {
                rasterize_mesh(m, true);
            }
        }
        for (const auto& m : meshes_) {
            if (m.role == GlbSubMesh::Role::Bulb) {
                rasterize_mesh(m, true);
            }
        }

        // Fast 1-pass silhouette edge anti-aliasing ONLY on transparent pixels directly
        // bordering an opaque silhouette pixel (< 2% of bbox pixels) for silky-smooth edges.
        if (cur_max_x >= cur_min_x && cur_max_y >= cur_min_y) {
            const int ax0 = std::max(1, cur_min_x - 1);
            const int ay0 = std::max(1, cur_min_y - 1);
            const int ax1 = std::min(W - 2, cur_max_x + 1);
            const int ay1 = std::min(H - 2, cur_max_y + 1);
            const int aw = ax1 - ax0 + 1;
            const int ah = ay1 - ay0 + 1;
            if (aw > 0 && ah > 0) {
                aa_scratch_.clear();
                for (int y = ay0; y <= ay1; ++y) {
                    const QRgb* r_prev = reinterpret_cast<const QRgb*>(frame_img_.constScanLine(y - 1));
                    const QRgb* r_curr = reinterpret_cast<const QRgb*>(frame_img_.constScanLine(y));
                    const QRgb* r_next = reinterpret_cast<const QRgb*>(frame_img_.constScanLine(y + 1));
                    for (int x = ax0; x <= ax1; ++x) {
                        if (r_curr[x] != 0) continue;
                        const QRgb n0 = r_curr[x - 1];
                        const QRgb n1 = r_curr[x + 1];
                        const QRgb n2 = r_prev[x];
                        const QRgb n3 = r_next[x];
                        const int cnt = (n0 != 0) + (n1 != 0) + (n2 != 0) + (n3 != 0);
                        if (cnt == 0) continue;
                        int sr = 0, sg = 0, sb = 0, sa = 0;
                        auto acc = [&](QRgb c) {
                            if (c != 0) {
                                sr += qRed(c); sg += qGreen(c); sb += qBlue(c); sa += qAlpha(c);
                            }
                        };
                        acc(n0); acc(n1); acc(n2); acc(n3);
                        // Premultiplied coverage proportional to opaque neighbor count (1/5 .. 4/5)
                        const int cov = (cnt * 192) >> 2;  // 48, 96, 144, 192
                        const int ar = (sr * cov) / (cnt * 255);
                        const int ag = (sg * cov) / (cnt * 255);
                        const int ab = (sb * cov) / (cnt * 255);
                        const int aa = (sa * cov) / (cnt * 255);
                        aa_scratch_.push_back({x, y, qRgba(ar, ag, ab, aa)});
                    }
                }
                for (const auto& px : aa_scratch_) {
                    reinterpret_cast<QRgb*>(frame_img_.scanLine(px.y))[px.x] = px.color;
                }
                cur_min_x = std::max(0, cur_min_x - 1);
                cur_min_y = std::max(0, cur_min_y - 1);
                cur_max_x = std::min(W - 1, cur_max_x + 1);
                cur_max_y = std::min(H - 1, cur_max_y + 1);
            }
        }

        lamp_min_x_ = cur_min_x;
        lamp_min_y_ = cur_min_y;
        lamp_max_x_ = cur_max_x;
        lamp_max_y_ = cur_max_y;
    }

    void toggleThemeWithRecoil() {
        auto& tm = finn::ui::FinnThemeManager::instance();
        tm.setDark(!tm.isDark());
        const bool turning_on = !tm.isDark();
        target_light_ = turning_on ? 1.0f : 0.0f;
        light_flash_ = 1.0f;
        light_phase_ = 0.0f;
        pull_vel_y_ -= 1.5f;
        vel_z_ += 0.40f;
        wire_bow_vel_z_ -= 0.55f;
        play_lamp_switch_sound(turning_on);
        emit themeToggled(tm.isDark());
    }

    void ensureAnimating() {
        if (!timer_.isActive()) {
            phys_clock_.restart();
            timer_.start();
        }
    }

    void stepPhysics() {
        const qint64 ns = phys_clock_.isValid() ? phys_clock_.nsecsElapsed() : 16000000LL;
        phys_clock_.restart();
        const float raw_dt = std::clamp(static_cast<float>(ns) * 1e-9f, 0.001f, 0.033f);
        const int substeps = (raw_dt > 0.018f) ? 2 : 1;
        const float dt = raw_dt / static_cast<float>(substeps);

        for (int s = 0; s < substeps; ++s) {
            constexpr float kGravityOverLen = 14.0f;
            constexpr float kPendulumDamp = 2.2f;
            float acc_z = 0.0f;
            float acc_x = 0.0f;
            if (!dragging_) {
                acc_z = -kGravityOverLen * std::sin(angle_z_) - kPendulumDamp * vel_z_;
                acc_x = -kGravityOverLen * std::sin(angle_x_) - kPendulumDamp * vel_x_;
                vel_z_ = std::clamp(vel_z_ + acc_z * dt, -5.5f, 5.5f);
                vel_x_ = std::clamp(vel_x_ + acc_x * dt, -5.5f, 5.5f);
                angle_z_ += vel_z_ * dt;
                angle_x_ += vel_x_ * dt;
                if (angle_z_ > 1.45f || angle_z_ < -1.45f) {
                    angle_z_ = std::clamp(angle_z_, -1.45f, 1.45f);
                    vel_z_ *= -0.25f;
                }
                if (angle_x_ > 1.45f || angle_x_ < -1.45f) {
                    angle_x_ = std::clamp(angle_x_, -1.45f, 1.45f);
                    vel_x_ *= -0.25f;
                }
            } else {
                const float drag_damp = std::exp(-10.0f * dt);
                vel_z_ *= drag_damp;
                vel_x_ *= drag_damp;
            }

            constexpr float kWireStiff = 28.0f;
            constexpr float kWireDamp = 3.2f;
            const float bow_acc_z = -kWireStiff * wire_bow_z_ - kWireDamp * wire_bow_vel_z_ - 0.18f * acc_z;
            wire_bow_vel_z_ = std::clamp(wire_bow_vel_z_ + bow_acc_z * dt, -3.0f, 3.0f);
            wire_bow_z_ = std::clamp(wire_bow_z_ + wire_bow_vel_z_ * dt, -0.55f, 0.55f);

            constexpr float kHeadStiff = 32.0f;
            constexpr float kHeadDamp = 4.6f;
            const float head_acc_z = -kHeadStiff * head_angle_z_ - kHeadDamp * head_vel_z_ - 0.22f * acc_z;
            const float head_acc_x = -kHeadStiff * head_angle_x_ - kHeadDamp * head_vel_x_ - 0.22f * acc_x;
            head_vel_z_ = std::clamp(head_vel_z_ + head_acc_z * dt, -2.0f, 2.0f);
            head_vel_x_ = std::clamp(head_vel_x_ + head_acc_x * dt, -2.0f, 2.0f);
            head_angle_z_ = std::clamp(head_angle_z_ + head_vel_z_ * dt, -0.10f, 0.10f);
            head_angle_x_ = std::clamp(head_angle_x_ + head_vel_x_ * dt, -0.10f, 0.10f);

            if (!dragging_) {
                constexpr float kSpring = 65.0f;
                constexpr float kSpringDamp = 7.5f;
                const float acc_y = -kSpring * pull_y_ - kSpringDamp * pull_vel_y_;
                pull_vel_y_ += acc_y * dt;
                pull_y_ = std::max(0.0f, pull_y_ + pull_vel_y_ * dt);
            }

            // dt-independent exponential illumination smoothing
            const float light_lambda = (target_light_ > 0.5f) ? 17.0f : 7.3f;
            light_anim_ += (target_light_ - light_anim_) * (1.0f - std::exp(-light_lambda * dt));
            if (std::abs(target_light_ - light_anim_) < 0.003f) {
                light_anim_ = target_light_;
            }
            if (light_flash_ > 0.0f) {
                light_phase_ += dt * 36.0f;
                const float flash_lambda = (target_light_ > 0.5f) ? 9.4f : 8.0f;
                light_flash_ *= std::exp(-flash_lambda * dt);
                if (light_flash_ < 0.004f) {
                    light_flash_ = 0.0f;
                }
            }
        }

        raster_dirty_ = true;
        update();

        const bool resting = !dragging_ &&
            std::abs(angle_z_) < 0.0015f && std::abs(vel_z_) < 0.0015f &&
            std::abs(angle_x_) < 0.0015f && std::abs(vel_x_) < 0.0015f &&
            std::abs(head_angle_z_) < 0.0015f && std::abs(head_vel_z_) < 0.0015f &&
            std::abs(head_angle_x_) < 0.0015f && std::abs(head_vel_x_) < 0.0015f &&
            std::abs(wire_bow_z_) < 0.0015f && std::abs(wire_bow_vel_z_) < 0.0015f &&
            std::abs(pull_y_) < 0.0015f && std::abs(pull_vel_y_) < 0.0015f &&
            std::abs(target_light_ - light_anim_) < 0.001f &&
            light_flash_ < 0.002f;
        if (resting) {
            angle_z_ = vel_z_ = angle_x_ = vel_x_ = 0.0f;
            head_angle_z_ = head_vel_z_ = head_angle_x_ = head_vel_x_ = 0.0f;
            wire_bow_z_ = wire_bow_vel_z_ = 0.0f;
            pull_y_ = pull_vel_y_ = 0.0f;
            timer_.stop();
        }
    }

    struct AaPixel {
        int x;
        int y;
        QRgb color;
    };

    std::vector<GlbSubMesh> meshes_;
    std::vector<XformVert> xform_scratch_;
    std::vector<AaPixel> aa_scratch_;
    QImage frame_img_;
    std::vector<float> zbuf_;
    qreal raster_dpr_ = 1.0;
    int lamp_min_x_ = 0;
    int lamp_min_y_ = 0;
    int lamp_max_x_ = -1;
    int lamp_max_y_ = -1;
    bool raster_dirty_ = true;

    QImage sprite_moon_wall_;
    QImage sprite_moon_floor_;
    QImage sprite_wall_bounce_;
    QImage sprite_beam_lobe_;
    QImage sprite_floor_glow_;
    QImage sprite_wall_shadow_;
    QImage sprite_ground_shadow_;
    QImage sprite_halo_;
    QImage sprite_cord_shadow_;

    QTimer timer_;
    QElapsedTimer phys_clock_;

    bool dragging_ = false;
    bool toggled_on_drag_ = false;
    QPoint press_pos_;
    QPoint last_pos_;
    float drag_angle_offset_ = 0.0f;

    float angle_z_ = 0.0f;
    float vel_z_ = 0.0f;
    float angle_x_ = 0.0f;
    float vel_x_ = 0.0f;
    float head_angle_z_ = 0.0f;
    float head_vel_z_ = 0.0f;
    float head_angle_x_ = 0.0f;
    float head_vel_x_ = 0.0f;
    float wire_bow_z_ = 0.0f;
    float wire_bow_vel_z_ = 0.0f;
    float pull_y_ = 0.0f;
    float pull_vel_y_ = 0.0f;

    float light_anim_ = 1.0f;
    float target_light_ = 1.0f;
    float light_flash_ = 0.0f;
    float light_phase_ = 0.0f;
};

}  // namespace finn::oobe
