// Horizon / Switch 2 audio output service (audout:u and aud:u cmd 1 IAudioOutManager / IAudioOut)
// backed by SDL3 audio stream playback and real-time buffer release pacing.
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include <SDL3/SDL.h>

#include "audren.h"
#include "cfg.h"
#include "game_profile.h"
#include "host.h"
#include "ipc.h"
#include "platform/platform.h"

#define AUDOUT_MAX_QUEUED 32u
#define AUDOUT_MAX_RELEASED 64u

static int audout_ue5_surround(void) {
    return game_profile_has(GAME_QUIRK_UE5_CVAR_RES) && audio_output_channels() == 6;
}

typedef struct {
    uint64_t tag;
    uint64_t data_addr;
    uint64_t data_size;
} AudoutBuf;

typedef struct {
    PlatMutex lock;
    PlatThread *thread;
    volatile int32_t alive;
    uint32_t sample_rate, channels, format;
    volatile uint32_t state;   // 0 = Started, 1 = Stopped
    float volume;
    uint32_t event;
    uint64_t played_samples;
    AudoutBuf queued[AUDOUT_MAX_QUEUED];
    uint32_t q_head, q_count;
    uint64_t released[AUDOUT_MAX_RELEASED];
    uint32_t r_head, r_count;
    SDL_AudioStream *stream;
} AudioOut;

static IpcBuffer pick_buf(const IpcBuffer *a, unsigned na, const IpcBuffer *b, unsigned nb, unsigned i) {
    IpcBuffer x = i < na ? a[i] : (IpcBuffer){0}, y = i < nb ? b[i] : (IpcBuffer){0};
    return x.size ? x : y;
}

static void mark_auto_out(const IpcRequest *rq, IpcResponse *rs) {
    for (unsigned i = 0; i < rq->nc && rs->nxout < IPC_MAX_BUF; i++) {
        if (rq->c[i].size && (i >= rq->nb || !rq->b[i].size))
            rs->xout[rs->nxout++] = (IpcBuffer){rq->c[i].addr, rq->c[i].size, i};
    }
}

static void push_released_locked(AudioOut *o, uint64_t tag) {
    if (o->r_count >= AUDOUT_MAX_RELEASED) {
        o->r_head = (o->r_head + 1) % AUDOUT_MAX_RELEASED;
        o->r_count--;
    }
    o->released[(o->r_head + o->r_count) % AUDOUT_MAX_RELEASED] = tag;
    o->r_count++;
}

static int drain_queued_to_released_locked(AudioOut *o) {
    int moved = 0;
    while (o->q_count > 0) {
        AudoutBuf b = o->queued[o->q_head];
        o->q_head = (o->q_head + 1) % AUDOUT_MAX_QUEUED;
        o->q_count--;
        push_released_locked(o, b.tag);
        moved++;
    }
    return moved;
}

static float audout_host_volume(void) {
    if (!cfg_get("TOTK_VOLUME")) return 1.0f;
    double pct = cfg_double("TOTK_VOLUME");
    if (pct <= 0.0) return 0.0f;
    if (pct >= 100.0) return 1.0f;
    return (float)(pct / 100.0);
}

static void open_sdl_stream(AudioOut *o) {
    const char *mode = cfg_get("TOTK_AUDIO");
    if ((mode && !strcmp(mode, "none")) || cfg_get("TOTK_AUDIO_OFF")) {
        rt_log("audout: TOTK_AUDIO=none: running without audio device");
        return;
    }
    if (!SDL_InitSubSystem(SDL_INIT_AUDIO)) {
        rt_log("audout: SDL audio init failed (%s): running silently", SDL_GetError());
        return;
    }
    SDL_AudioSpec spec = {SDL_AUDIO_S16, (int)o->channels, (int)o->sample_rate};
    o->stream = SDL_OpenAudioDeviceStream(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, NULL, NULL);
    if (!o->stream) {
        rt_log("audout: no output device (%s): running silently", SDL_GetError());
        return;
    }
    float gain = o->volume * audout_host_volume();
    SDL_SetAudioStreamGain(o->stream, gain);
    SDL_AudioSpec dev = {0};
    SDL_GetAudioDeviceFormat(SDL_GetAudioStreamDevice(o->stream), &dev, NULL);
    const char *dname = SDL_GetAudioDeviceName(SDL_GetAudioStreamDevice(o->stream));
    rt_log("audout: SDL device '%s' opened (%u Hz %u ch PCM16, host device %d ch, gain=%.2f)",
           dname ? dname : "default", o->sample_rate, o->channels, dev.channels, gain);
}

static void audout_thread(void *arg) {
    AudioOut *o = arg;
    float last_gain = -1.0f;
    uint32_t logged_bufs = 0;
    uint32_t logged_nonzero = 0;
    while (__atomic_load_n(&o->alive, __ATOMIC_ACQUIRE)) {
        AudoutBuf b = {0};
        int have = 0;
        uint32_t rate = 48000, ch = 2;
        float vol = 1.0f;
        SDL_AudioStream *stream = NULL;

        plat_mutex_lock(&o->lock);
        if (__atomic_load_n(&o->state, __ATOMIC_ACQUIRE) == 0 && o->q_count > 0) {
            b = o->queued[o->q_head];
            o->q_head = (o->q_head + 1) % AUDOUT_MAX_QUEUED;
            o->q_count--;
            rate = o->sample_rate;
            ch = o->channels;
            vol = o->volume;
            stream = o->stream;
            have = 1;
        }
        plat_mutex_unlock(&o->lock);

        if (!have) {
            plat_sleep_ms(2);
            continue;
        }

        if (stream) {
            float gain = vol * audout_host_volume();
            if (gain != last_gain) {
                SDL_SetAudioStreamGain(stream, gain);
                last_gain = gain;
            }
        }

        if (stream && b.data_size > 0 && b.data_size <= (16ull << 20) &&
            plat_mem_readable((uintptr_t)b.data_addr, (size_t)b.data_size)) {
            if (logged_bufs == 0 || logged_nonzero == 0 ||
                ((rt_trace & RT_TRACE_AUDIO) && ch == 6 && (logged_bufs % 120u) == 0u)) {
                const int16_t *pcm = (const int16_t *)(uintptr_t)b.data_addr;
                size_t n = (size_t)(b.data_size / 2u);
                int peak = 0;
                int ch_peak[6] = {0};
                for (size_t i = 0; i < n; i++) {
                    int v = pcm[i] < 0 ? -(int)pcm[i] : (int)pcm[i];
                    if (v > peak) peak = v;
                    if (ch >= 1 && ch <= 6) {
                        size_t cidx = i % ch;
                        if (v > ch_peak[cidx]) ch_peak[cidx] = v;
                    }
                }
                if (logged_bufs == 0) {
                    rt_log("audout: first buffer submitted (%llu bytes, %u ch, peak=%d)",
                           (unsigned long long)b.data_size, ch, peak);
                }
                if (peak > 0 && logged_nonzero == 0) {
                    if (ch == 6) {
                        rt_log("audout: first non-silent 5.1 PCM buffer #%u (%llu bytes, peaks FL=%d FR=%d C=%d LFE=%d RL=%d RR=%d)",
                               logged_bufs, (unsigned long long)b.data_size,
                               ch_peak[0], ch_peak[1], ch_peak[2], ch_peak[3], ch_peak[4], ch_peak[5]);
                    } else {
                        rt_log("audout: first non-silent PCM buffer #%u (%llu bytes, peak=%d)",
                               logged_bufs, (unsigned long long)b.data_size, peak);
                    }
                    logged_nonzero = 1;
                } else if ((rt_trace & RT_TRACE_AUDIO) && ch == 6 && (logged_bufs % 120u) == 0u && logged_bufs > 0) {
                    rt_log("audout: 5.1 PCM buf #%u (%llu bytes, peaks FL=%d FR=%d C=%d LFE=%d RL=%d RR=%d)",
                           logged_bufs, (unsigned long long)b.data_size,
                           ch_peak[0], ch_peak[1], ch_peak[2], ch_peak[3], ch_peak[4], ch_peak[5]);
                }
                logged_bufs++;
            } else {
                logged_bufs++;
            }
            SDL_PutAudioStreamData(stream, (const void *)(uintptr_t)b.data_addr, (int)b.data_size);
        }

        uint64_t bpf = (uint64_t)ch * 2u;
        uint64_t frames = bpf ? b.data_size / bpf : 0;
        if (stream) {
            uint64_t limit = b.data_size * 2u;
            while (__atomic_load_n(&o->alive, __ATOMIC_ACQUIRE) &&
                   __atomic_load_n(&o->state, __ATOMIC_ACQUIRE) == 0 &&
                   (uint64_t)SDL_GetAudioStreamQueued(stream) > limit) {
                plat_sleep_ms(2);
            }
        } else {
            uint64_t dur_ms = (frames && rate) ? (frames * 1000ull + rate - 1) / rate : 1;
            if (dur_ms > 200) dur_ms = 200;
            for (uint64_t elapsed = 0;
                 elapsed < dur_ms &&
                 __atomic_load_n(&o->alive, __ATOMIC_ACQUIRE) &&
                 __atomic_load_n(&o->state, __ATOMIC_ACQUIRE) == 0;
                 elapsed += 5) {
                uint64_t step = dur_ms - elapsed;
                plat_sleep_ms((uint32_t)(step > 5 ? 5 : step));
            }
        }

        plat_mutex_lock(&o->lock);
        o->played_samples += frames;
        push_released_locked(o, b.tag);
        plat_mutex_unlock(&o->lock);
        kern_event_signal(o->event);
    }
}

static void audout_close(void *arg) {
    AudioOut *o = arg;
    if (!o) return;
    plat_xchg32(&o->alive, 0);
    int away = kern_core_away();
    if (o->thread) plat_thread_join(o->thread);
    kern_core_back(&away);
    if (o->stream) SDL_DestroyAudioStream(o->stream);
    if (o->event) kern_handle_close(o->event);
    free(o);
}

static void audout_handler(IpcSession *s, const IpcRequest *rq, IpcResponse *rs) {
    AudioOut *o = s->state;
    switch (rq->cmd) {
    case 0: {   // GetAudioOutState
        uint32_t st = __atomic_load_n(&o->state, __ATOMIC_ACQUIRE);
        IPC_OUT(rs, st);
        return;
    }
    case 1:   // StartAudioOut
        plat_mutex_lock(&o->lock);
        __atomic_store_n(&o->state, 0u, __ATOMIC_RELEASE);
        if (o->stream) SDL_ResumeAudioStreamDevice(o->stream);
        plat_mutex_unlock(&o->lock);
        return;
    case 2: {   // StopAudioOut
        int moved;
        plat_mutex_lock(&o->lock);
        __atomic_store_n(&o->state, 1u, __ATOMIC_RELEASE);
        if (o->stream) {
            SDL_PauseAudioStreamDevice(o->stream);
            SDL_ClearAudioStream(o->stream);
        }
        moved = drain_queued_to_released_locked(o);
        plat_mutex_unlock(&o->lock);
        if (moved) kern_event_signal(o->event);
        return;
    }
    case 3: case 7: {   // AppendAudioOutBuffer / AppendAudioOutBufferAuto
        uint64_t tag = IPC_ARG(rq, uint64_t, 0);
        IpcBuffer in = pick_buf(rq->a, rq->na, rq->x, rq->nx, 0);
        if (in.size < 40) { rs->result = 0x299u; return; }
        const uint64_t *d = ipc_guest(in.addr, 40);
        uint64_t buf_addr = d[1];
        uint64_t buf_size = d[2];
        uint64_t data_size = d[3];
        uint64_t data_off = d[4];
        // Switch 2 SetAudioOutBufferInfo(buf, ptr, cap, size) does not zero d[4] (data_offset);
        // ignore uninitialized garbage in d[4] so valid PCM buffers are not rejected as unreadable.
        if (data_off > buf_size || data_size > buf_size - data_off) data_off = 0;
        uint64_t data_addr = buf_addr + data_off;
        if (data_addr < d[1]) { rs->result = 0x299u; return; }
        plat_mutex_lock(&o->lock);
        if (o->q_count >= AUDOUT_MAX_QUEUED) {
            plat_mutex_unlock(&o->lock);
            rs->result = 0x299u;
            return;
        }
        o->queued[(o->q_head + o->q_count) % AUDOUT_MAX_QUEUED] = (AudoutBuf){tag, data_addr, data_size};
        o->q_count++;
        plat_mutex_unlock(&o->lock);
        return;
    }
    case 4:   // RegisterBufferEvent
        rs->copy[rs->ncopy++] = kern_event_readable(o->event);
        return;
    case 5: case 8: {   // GetReleasedAudioOutBuffers / GetReleasedAudioOutBuffersAuto
        IpcBuffer out = pick_buf(rq->b, rq->nb, rq->c, rq->nc, 0);
        uint64_t *dst = out.size >= 8 ? ipc_guest(out.addr, out.size) : NULL;
        uint32_t max_tags = dst ? (uint32_t)(out.size / 8) : 0;
        uint32_t count = 0;
        plat_mutex_lock(&o->lock);
        while (count < max_tags && o->r_count > 0) {
            dst[count++] = o->released[o->r_head];
            o->r_head = (o->r_head + 1) % AUDOUT_MAX_RELEASED;
            o->r_count--;
        }
        plat_mutex_unlock(&o->lock);
        if (rq->cmd == 8) mark_auto_out(rq, rs);
        IPC_OUT(rs, count);
        return;
    }
    case 6: {   // ContainsAudioOutBuffer
        uint64_t tag = IPC_ARG(rq, uint64_t, 0);
        uint8_t found = 0;
        plat_mutex_lock(&o->lock);
        for (uint32_t i = 0; i < o->q_count; i++) {
            if (o->queued[(o->q_head + i) % AUDOUT_MAX_QUEUED].tag == tag) {
                found = 1;
                break;
            }
        }
        plat_mutex_unlock(&o->lock);
        IPC_OUT(rs, found);
        return;
    }
    case 9: {   // GetAudioOutBufferCount
        plat_mutex_lock(&o->lock);
        uint32_t cnt = o->q_count;
        plat_mutex_unlock(&o->lock);
        IPC_OUT(rs, cnt);
        return;
    }
    case 10: {   // GetAudioOutPlayedSampleCount
        plat_mutex_lock(&o->lock);
        uint64_t played = o->played_samples;
        plat_mutex_unlock(&o->lock);
        IPC_OUT(rs, played);
        return;
    }
    case 11: {   // FlushAudioOutBuffers
        int moved;
        plat_mutex_lock(&o->lock);
        if (o->stream) SDL_ClearAudioStream(o->stream);
        moved = drain_queued_to_released_locked(o);
        plat_mutex_unlock(&o->lock);
        if (moved) kern_event_signal(o->event);
        uint8_t flushed = moved > 0 ? 1 : 0;
        IPC_OUT(rs, flushed);
        return;
    }
    case 12: {   // SetAudioOutVolume
        float vol = IPC_ARG(rq, float, 0);
        plat_mutex_lock(&o->lock);
        o->volume = vol;
        if (o->stream) SDL_SetAudioStreamGain(o->stream, vol * audout_host_volume());
        plat_mutex_unlock(&o->lock);
        return;
    }
    case 13: {   // GetAudioOutVolume
        plat_mutex_lock(&o->lock);
        float vol = o->volume;
        plat_mutex_unlock(&o->lock);
        IPC_OUT(rs, vol);
        return;
    }
    default:
        ipc_unimplemented(s, rq);
    }
}

void audout_manager_handler(IpcSession *s, const IpcRequest *rq, IpcResponse *rs) {
    static const char dev_name[] = "DeviceOut";
    switch (rq->cmd) {
    case 0: case 2: {   // ListAudioOuts / ListAudioOutsAuto
        IpcBuffer out = pick_buf(rq->b, rq->nb, rq->c, rq->nc, 0);
        if (out.size > 0) {
            uint64_t n = out.size < 0x100 ? out.size : 0x100;
            uint8_t *dst = ipc_guest(out.addr, n);
            memset(dst, 0, (size_t)n);
            size_t cp = sizeof(dev_name) < (size_t)n ? sizeof(dev_name) : (size_t)n;
            memcpy(dst, dev_name, cp);
            dst[cp - 1] = '\0';
        }
        if (rq->cmd == 2) mark_auto_out(rq, rs);
        uint32_t count = 1;
        IPC_OUT(rs, count);
        return;
    }
    case 1: case 3: {   // OpenAudioOut / OpenAudioOutAuto
        uint32_t rate = rq->data_size >= 4 ? IPC_ARG(rq, uint32_t, 0) : 0;
        uint16_t ch = rq->data_size >= 6 ? IPC_ARG(rq, uint16_t, 4) : 0;
        rate = rate ? rate : 48000;
        int want = audio_output_channels();
        if (ch == 0 || ch > 6) {
            ch = (uint16_t)want;
        } else if (ch == 2 && audout_ue5_surround()) {
            ch = 6;
            rt_log("audout: upgrading UE5 OpenAudioOut channel count 2 -> 6 for native 5.1 surround");
        }

        IpcBuffer out = pick_buf(rq->b, rq->nb, rq->c, rq->nc, 0);
        if (out.size > 0) {
            uint64_t n = out.size < 0x100 ? out.size : 0x100;
            uint8_t *dst = ipc_guest(out.addr, n);
            memset(dst, 0, (size_t)n);
            size_t cp = sizeof(dev_name) < (size_t)n ? sizeof(dev_name) : (size_t)n;
            memcpy(dst, dev_name, cp);
            dst[cp - 1] = '\0';
        }
        if (rq->cmd == 3) mark_auto_out(rq, rs);

        AudioOut *o = calloc(1, sizeof *o);
        if (!o) rt_fatal("audout: out of memory");
        o->lock = (PlatMutex)PLAT_MUTEX_INIT;
        o->alive = 1;
        o->sample_rate = rate;
        o->channels = ch;
        o->format = 2;
        o->state = 1;
        o->volume = 1.0f;
        o->event = kern_event_new();
        open_sdl_stream(o);
        o->thread = plat_thread_new(audout_thread, o, "audout");
        if (!o->thread) rt_fatal("audout: cannot start playback thread");

        rt_log("audout: opened 'DeviceOut' %u Hz %u ch PCM16", o->sample_rate, o->channels);
        struct { uint32_t rate, ch, fmt, state; } out_p = {o->sample_rate, o->channels, 2u, 1u};
        IPC_OUT(rs, out_p);
        rs->move[rs->nmove++] = ipc_session_new("IAudioOut", audout_handler, o, audout_close);
        return;
    }
    default:
        ipc_unimplemented(s, rq);
    }
}

// ---- nn::audio::*Resampler* host overrides for native 5.1 surround on UE5 NintendoAudioMixer
// UE5's NintendoAudioMixer dynamically queries GetAudioOutChannelCount() for its internal spatial
// mixer and OutputChannelArray ([FL, FR, C, LFE, RL, RR]), but passes literal 2 to OpenDefaultAudioOut,
// GetRequiredBufferSizeForResampler, InitializeResampler, and uses (sampleCount << 2) for byte sizing.
// When 5.1 surround is active on a UE5 title, we upgrade the resampler workspace and processing from
// 2 ch -> 6 ch and scale the reported sample count by (6/2 = 3) so the caller's (count << 2) yields
// the exact 6-channel PCM16 byte size (outFrames * 6 * 2) with zero overflow and exact rational pacing.
#define HOST_RSMP_MAGIC 0x52534D50u

typedef struct {
    uint64_t buf_addr;
    uint64_t buf_size;
    int32_t in_rate;
    int32_t out_rate;
    int32_t channels;
    int32_t pad;
} GuestResamplerType;

typedef struct {
    uint32_t magic;
    int32_t in_rate;
    int32_t out_rate;
    int32_t channels;    // actual channels processed (1..6)
    int32_t guest_ch;    // channel count caller passed (e.g. 2)
    int64_t phase_num;   // exact rational phase numerator (denominator = out_rate)
    int16_t hist[6][3];  // last 3 input samples per channel: [0]=s[-3], [1]=s[-2], [2]=s[-1]
} HostResamplerState;

static inline int16_t rsmp_catmull_rom(double p0, double p1, double p2, double p3, double t) {
    double t2 = t * t, t3 = t2 * t;
    double v = 0.5 * ((2.0 * p1) +
                      (-p0 + p2) * t +
                      (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 +
                      (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
    long iv = lrint(v);
    if (iv > 32767) iv = 32767;
    else if (iv < -32768) iv = -32768;
    return (int16_t)iv;
}

static void ov_resampler_required_size(Cpu *c) {
    int32_t ch = (int32_t)(uint32_t)arg_x(c, 0);
    int32_t eff = (ch == 2 && audout_ue5_surround()) ? 6 : ch;
    if (eff < 1) eff = 1;
    ret_x(c, (uint64_t)eff * 0x260ull);
}

static void ov_resampler_init(Cpu *c) {
    uint64_t r_addr = arg_x(c, 0);
    uint64_t buf_addr = arg_x(c, 1);
    uint64_t buf_size = arg_x(c, 2);
    int32_t in_rate = (int32_t)(uint32_t)arg_x(c, 3);
    int32_t out_rate = (int32_t)(uint32_t)arg_x(c, 4);
    int32_t guest_ch = (int32_t)(uint32_t)arg_x(c, 5);
    int32_t eff_ch = (guest_ch == 2 && audout_ue5_surround()) ? 6 : guest_ch;
    if (!r_addr || !buf_addr || buf_size < sizeof(HostResamplerState) ||
        in_rate <= 0 || out_rate <= 0 || eff_ch < 1 || eff_ch > 6) {
        ret_x(c, 0x899u);
        return;
    }
    GuestResamplerType *gr = (GuestResamplerType *)(uintptr_t)r_addr;
    gr->buf_addr = buf_addr;
    gr->buf_size = buf_size;
    gr->in_rate = in_rate;
    gr->out_rate = out_rate;
    gr->channels = eff_ch;
    gr->pad = 0;

    HostResamplerState *st = (HostResamplerState *)(uintptr_t)buf_addr;
    memset(st, 0, sizeof *st);
    st->magic = HOST_RSMP_MAGIC;
    st->in_rate = in_rate;
    st->out_rate = out_rate;
    st->channels = eff_ch;
    st->guest_ch = guest_ch > 0 ? guest_ch : eff_ch;
    st->phase_num = 0;
    rt_log("audout: resampler initialized %d Hz -> %d Hz (%d ch, guest requested %d ch)",
           in_rate, out_rate, eff_ch, guest_ch);
    ret_x(c, 0u);
}

static void ov_resampler_output_count(Cpu *c) {
    uint64_t r_addr = arg_x(c, 0);
    int32_t in_samples = (int32_t)(uint32_t)arg_x(c, 1);
    if (!r_addr || in_samples <= 0) {
        ret_x(c, 0u);
        return;
    }
    const GuestResamplerType *gr = (const GuestResamplerType *)(uintptr_t)r_addr;
    int32_t scale = 1;
    if (gr->buf_addr && gr->buf_size >= sizeof(HostResamplerState)) {
        const HostResamplerState *st = (const HostResamplerState *)(uintptr_t)gr->buf_addr;
        if (st->magic == HOST_RSMP_MAGIC && st->guest_ch > 0 && st->channels >= st->guest_ch)
            scale = st->channels / st->guest_ch;
    }
    int32_t out_frames = (int32_t)ceil((double)in_samples * (double)gr->out_rate / (double)gr->in_rate) + 2;
    ret_x(c, (uint32_t)(out_frames * scale));
}

static void ov_resampler_process(Cpu *c) {
    uint64_t r_addr = arg_x(c, 0);
    uint64_t out_cnt_addr = arg_x(c, 1);
    uint64_t out_buf_addr = arg_x(c, 2);
    uint64_t out_buf_bytes = arg_x(c, 3);
    uint64_t in_buf_addr = arg_x(c, 4);
    int32_t in_frames = (int32_t)(uint32_t)arg_x(c, 5);
    if (!r_addr || !out_cnt_addr || !out_buf_addr || !in_buf_addr || in_frames < 0) {
        ret_x(c, 0x899u);
        return;
    }
    GuestResamplerType *gr = (GuestResamplerType *)(uintptr_t)r_addr;
    if (!gr->buf_addr || gr->buf_size < sizeof(HostResamplerState)) {
        ret_x(c, 0x899u);
        return;
    }
    HostResamplerState *st = (HostResamplerState *)(uintptr_t)gr->buf_addr;
    if (st->magic != HOST_RSMP_MAGIC || st->channels < 1 || st->channels > 6 ||
        st->in_rate <= 0 || st->out_rate <= 0) {
        ret_x(c, 0x899u);
        return;
    }
    const int ch = st->channels;
    const int scale = (st->guest_ch > 0 && ch >= st->guest_ch) ? (ch / st->guest_ch) : 1;
    const int16_t *in_pcm = (const int16_t *)(uintptr_t)in_buf_addr;
    int16_t *out_pcm = (int16_t *)(uintptr_t)out_buf_addr;
    const int32_t max_out = (int32_t)(out_buf_bytes / ((uint64_t)ch * sizeof(int16_t)));
    int32_t out_frames = 0;

    if (in_frames > 0 && max_out > 0) {
        const int64_t in_step = st->in_rate;
        const int64_t den = st->out_rate;
        const int64_t limit = (int64_t)in_frames * den;
        int64_t num = st->phase_num;
        while (num < limit && out_frames < max_out) {
            int32_t i = (int32_t)(num / den);
            double t = (double)(num % den) / (double)den;
            for (int k = 0; k < ch; k++) {
                double p0 = (i - 3 < 0) ? (double)st->hist[k][i]     : (double)in_pcm[(size_t)(i - 3) * (size_t)ch + (size_t)k];
                double p1 = (i - 2 < 0) ? (double)st->hist[k][i + 1] : (double)in_pcm[(size_t)(i - 2) * (size_t)ch + (size_t)k];
                double p2 = (i - 1 < 0) ? (double)st->hist[k][i + 2] : (double)in_pcm[(size_t)(i - 1) * (size_t)ch + (size_t)k];
                double p3 = (double)in_pcm[(size_t)i * (size_t)ch + (size_t)k];
                out_pcm[(size_t)out_frames * (size_t)ch + (size_t)k] = rsmp_catmull_rom(p0, p1, p2, p3, t);
            }
            out_frames++;
            num += in_step;
        }
        st->phase_num = num - limit;

        // Update 3-sample per-channel history for click-free continuity across buffers.
        if (in_frames >= 3) {
            for (int k = 0; k < ch; k++) {
                st->hist[k][0] = in_pcm[(size_t)(in_frames - 3) * (size_t)ch + (size_t)k];
                st->hist[k][1] = in_pcm[(size_t)(in_frames - 2) * (size_t)ch + (size_t)k];
                st->hist[k][2] = in_pcm[(size_t)(in_frames - 1) * (size_t)ch + (size_t)k];
            }
        } else {
            for (int f = 0; f < in_frames; f++) {
                for (int k = 0; k < ch; k++) {
                    st->hist[k][0] = st->hist[k][1];
                    st->hist[k][1] = st->hist[k][2];
                    st->hist[k][2] = in_pcm[(size_t)f * (size_t)ch + (size_t)k];
                }
            }
        }
    }
    *(int32_t *)(uintptr_t)out_cnt_addr = out_frames * scale;
    ret_x(c, 0u);
}

HOST_OVERRIDE("_ZN2nn5audio33GetRequiredBufferSizeForResamplerEi", ov_resampler_required_size);
HOST_OVERRIDE("_ZN2nn5audio19InitializeResamplerEPNS0_13ResamplerTypeEPvmiii", ov_resampler_init);
HOST_OVERRIDE("_ZN2nn5audio29GetResamplerOutputSampleCountEPKNS0_13ResamplerTypeEi", ov_resampler_output_count);
HOST_OVERRIDE("_ZN2nn5audio22ProcessResamplerBufferEPNS0_13ResamplerTypeEPiPsmPKsi", ov_resampler_process);
