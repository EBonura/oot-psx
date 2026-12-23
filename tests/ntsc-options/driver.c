#include <assert.h>
#include <stdio.h>
typedef unsigned char u8;
typedef struct {
  struct {
    int button;
  } press;
} Input;
typedef struct {
  Input input[1];
} GameState;
typedef struct {
  u8 readBuff[3];
} SramContext;
typedef struct {
  GameState state;
  SramContext sramCtx;
  int stickAdjX, stickAdjY, configMode;
} FileSelectState;
struct {
  u8 soundSetting, zTargetSetting;
} gSaveContext;
enum {
  FS_SETTING_AUDIO = 0,
  SOUND_SETTING_STEREO = 0,
  SOUND_SETTING_SURROUND = 3,
  CM_OPTIONS_TO_MAIN = 1,
  BTN_A = 1,
  BTN_B = 2,
  NA_SE_SY_FSEL_CURSOR = 1,
  NA_SE_SY_FSEL_DECIDE_L = 2
};
static int cues, writes, apply;
#define OOT_PAL_N64 0
#define CHECK_BTN_ALL(x, b) (((x) & (b)) == (b))
#define SFX_PLAY_CENTERED(s) (cues = cues * 10 + (s))
#define Sram_WriteSramHeader(p) (++writes)
#define Audio_SetSoundOutputMode(s) (apply = (s))
#define PRINTF(...)
#define PRINTF_COLOR_YELLOW()
#define PRINTF_RST()
#include "original.inc"
int main(void) {
  int values[] = {-80, -31, -30, 0, 30, 31, 80};
  for (int a = 0; a < 4; a++)
    for (int t = 0; t < 2; t++)
      for (int r = 0; r < 2; r++)
        for (int x = 0; x < 7; x++)
          for (int y = 0; y < 7; y++)
            for (int b = 0; b < 4; b++) {
              FileSelectState f = {0};
              f.stickAdjX = values[x];
              f.stickAdjY = values[y];
              f.state.input[0].press.button = b;
              gSaveContext.soundSetting = a;
              gSaveContext.zTargetSetting = t;
              sSelectedSetting = r;
              cues = writes = 0;
              apply = -1;
              FileSelect_UpdateOptionsMenu(&f.state);
              assert(writes == f.configMode && apply == (writes ? a : -1));
              assert(!writes || (f.sramCtx.readBuff[0] == a &&
                                 f.sramCtx.readBuff[1] == t));
              printf("%d %d %d %d %d\n", gSaveContext.soundSetting,
                     gSaveContext.zTargetSetting, sSelectedSetting, cues,
                     writes);
            }
}
