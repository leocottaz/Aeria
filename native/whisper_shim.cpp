// Pont minimal entre Rust (src/voice.rs) et whisper.cpp : les structures de paramètres de whisper changent
// d'une version à l'autre, on ne les expose donc pas à Rust ; seules ces quatre fonctions le sont.
#include "whisper.h"

#include <algorithm>
#include <atomic>
#include <cstring>
#include <string>
#include <thread>

namespace {
void QuietLog(ggml_log_level, const char*, void*) {}
struct Abort {
    const std::atomic<bool>* stop;
    const std::atomic<bool>* abort;
};
bool AbortCb(void* data) {
    auto* a = static_cast<Abort*>(data);
    return (a->stop && a->stop->load()) || (a->abort && a->abort->load());
}
} // namespace

extern "C" {

void* aeria_whisper_open(const char* path) {
    whisper_log_set(QuietLog, nullptr);
    whisper_context_params cp = whisper_context_default_params();
    cp.use_gpu = false;
    return whisper_init_from_file_with_params(path, cp);
}

void aeria_whisper_close(void* ctx) {
    if (ctx) whisper_free(static_cast<whisper_context*>(ctx));
}

// Transcrit pcm (16 kHz mono, flottants) en français ; écrit le texte UTF-8 dans out (terminé par 0) et renvoie
// sa longueur, ou -1. precise : vocabulaire de commandes ; beam : recherche en faisceau (plus juste, plus lente).
// stop et abort (des AtomicBool côté Rust, même représentation qu'un std::atomic<bool>) interrompent le calcul.
int aeria_whisper_run(void* ctx, const float* pcm, int n, int precise, int beam, const void* stop, const void* abort,
                      char* out, int cap) {
    whisper_full_params p = whisper_full_default_params(beam ? WHISPER_SAMPLING_BEAM_SEARCH : WHISPER_SAMPLING_GREEDY);
    if (beam) p.beam_search.beam_size = 4;
    p.language = "fr";
    p.translate = false;
    p.n_threads = (int)std::clamp<unsigned>(std::thread::hardware_concurrency() / 2, 2, 6);
    p.no_timestamps = true;
    p.single_segment = true;
    p.no_context = true;
    p.print_progress = p.print_realtime = p.print_timestamps = p.print_special = false;
    p.suppress_nst = true;
    p.temperature_inc = 0.0f;
    p.initial_prompt = precise ? "Aeria, mets un minuteur de dix minutes. Rappelle-moi d'appeler Paul demain à quatorze heures. Ajoute une tâche. Quelle heure est-il ?"
                               : "Aeria.";
    Abort a{static_cast<const std::atomic<bool>*>(stop), static_cast<const std::atomic<bool>*>(abort)};
    p.abort_callback = AbortCb;
    p.abort_callback_user_data = &a;
    auto* c = static_cast<whisper_context*>(ctx);
    if (whisper_full(c, p, pcm, n) != 0) return -1;
    std::string text;
    for (int i = 0, k = whisper_full_n_segments(c); i < k; i++) {
        const char* seg = whisper_full_get_segment_text(c, i);
        if (seg) text += seg;
    }
    int len = (int)std::min<size_t>(text.size(), cap > 0 ? (size_t)cap - 1 : 0);
    std::memcpy(out, text.data(), len);
    if (cap > 0) out[len] = 0;
    return len;
}

} // extern "C"
