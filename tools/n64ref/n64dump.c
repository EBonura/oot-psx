// Minimal mupen64plus frontend: boot a ROM, run to a target VI frame, dump the
// full 8 MB RDRAM to a file, quit. Uses the debugger-enabled core's
// DebugMemGetPointer(RDRAM). For OoT N64 camera/actor ground-truth vs the PS1 port.
//   usage: n64dump <rom> <target_frame> <out.bin>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <dlfcn.h>
#include "m64p_types.h"
#include "m64p_frontend.h"
#include "m64p_common.h"
#include "m64p_debugger.h"

#define FRONTEND_API_VERSION 0x020106
#define CORE_DEFAULT "/tmp/mupen64plus-core/projects/unix/libmupen64plus.dylib"
#define CORE_HOMEBREW "/opt/homebrew/lib/libmupen64plus.dylib"
#define PDIR "/opt/homebrew/lib/mupen64plus/"

static ptr_CoreDoCommand CoreDoCommand;
static ptr_DebugMemGetPointer DebugMemGetPtr;
static unsigned int g_target;
static const char *g_out;
static int g_done = 0;

static void dbgcb(void *c, int l, const char *m) { (void)c;(void)l;(void)m; }
static void statecb(void *c, m64p_core_param p, int v) { (void)c;(void)p;(void)v; }

static void framecb(unsigned int frame) {
    if (g_done || frame < g_target) return;
    unsigned char *rdram = (unsigned char *)DebugMemGetPtr(M64P_DBG_PTR_RDRAM);
    if (rdram) {
        FILE *f = fopen(g_out, "wb");
        fwrite(rdram, 1, 0x800000, f);
        fclose(f);
        fprintf(stderr, "OK: dumped 8MB RDRAM at frame %u -> %s\n", frame, g_out);
    } else {
        fprintf(stderr, "FAIL: DebugMemGetPointer(RDRAM) == NULL (debugger inactive)\n");
    }
    g_done = 1;
    CoreDoCommand(M64CMD_STOP, 0, NULL);
}

static m64p_dynlib_handle plug(const char *name, void *core) {
    char path[512];
    snprintf(path, sizeof path, "%s%s", PDIR, name);
    void *h = dlopen(path, RTLD_NOW);
    if (!h) { fprintf(stderr, "dlopen %s: %s\n", path, dlerror()); exit(1); }
    ptr_PluginStartup ps = (ptr_PluginStartup)dlsym(h, "PluginStartup");
    ps((m64p_dynlib_handle)core, NULL, dbgcb);
    return (m64p_dynlib_handle)h;
}

int main(int argc, char **argv) {
    if (argc < 4) { fprintf(stderr, "usage: %s <rom> <frame> <out.bin>\n", argv[0]); return 2; }
    g_target = (unsigned)atoi(argv[2]);
    g_out = argv[3];

    const char *core_path = getenv("M64P_CORE");
    if (!core_path || !core_path[0]) core_path = CORE_DEFAULT;
    void *core = dlopen(core_path, RTLD_NOW);
    if (!core && strcmp(core_path, CORE_HOMEBREW) != 0) {
        core_path = CORE_HOMEBREW;
        core = dlopen(core_path, RTLD_NOW);
    }
    if (!core) { fprintf(stderr, "core dlopen: %s\n", dlerror()); return 1; }
    ptr_CoreStartup CoreStartup = (ptr_CoreStartup)dlsym(core, "CoreStartup");
    ptr_CoreShutdown CoreShutdown = (ptr_CoreShutdown)dlsym(core, "CoreShutdown");
    ptr_CoreAttachPlugin CoreAttachPlugin = (ptr_CoreAttachPlugin)dlsym(core, "CoreAttachPlugin");
    CoreDoCommand = (ptr_CoreDoCommand)dlsym(core, "CoreDoCommand");
    DebugMemGetPtr = (ptr_DebugMemGetPointer)dlsym(core, "DebugMemGetPointer");
    if (!CoreStartup || !CoreDoCommand || !DebugMemGetPtr) { fprintf(stderr, "missing core syms\n"); return 1; }

    if (CoreStartup(FRONTEND_API_VERSION, NULL, NULL, NULL, dbgcb, NULL, statecb) != M64ERR_SUCCESS) {
        fprintf(stderr, "CoreStartup failed\n"); return 1;
    }

    FILE *rf = fopen(argv[1], "rb");
    if (!rf) { fprintf(stderr, "rom open fail\n"); return 1; }
    fseek(rf, 0, SEEK_END); long sz = ftell(rf); fseek(rf, 0, SEEK_SET);
    void *rom = malloc(sz);
    if (fread(rom, 1, sz, rf) != (size_t)sz) { fprintf(stderr, "rom read fail\n"); return 1; }
    fclose(rf);
    if (CoreDoCommand(M64CMD_ROM_OPEN, (int)sz, rom) != M64ERR_SUCCESS) {
        fprintf(stderr, "ROM_OPEN failed\n"); return 1;
    }
    free(rom);

    CoreAttachPlugin(M64PLUGIN_GFX,   plug("mupen64plus-video-rice.dylib", core));
    CoreAttachPlugin(M64PLUGIN_AUDIO, plug("mupen64plus-audio-sdl.dylib",  core));
    CoreAttachPlugin(M64PLUGIN_INPUT, plug("mupen64plus-input-sdl.dylib",  core));
    CoreAttachPlugin(M64PLUGIN_RSP,   plug("mupen64plus-rsp-hle.dylib",    core));

    m64p_frame_callback fcb = framecb;
    CoreDoCommand(M64CMD_SET_FRAME_CALLBACK, 0, (void *)fcb);

    CoreDoCommand(M64CMD_EXECUTE, 0, NULL); // blocks until STOP

    CoreShutdown();
    return g_done ? 0 : 3;
}
