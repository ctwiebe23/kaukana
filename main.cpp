#include <SDL3/SDL.h>
#include <SDL3/SDL_main.h>
#include <SDL3_ttf/SDL_ttf.h>
#include <md4c.h>

#include <algorithm>
#include <cctype>
#include <cmath>
#include <map>
#include <string>
#include <vector>

enum { BOLD = 1, ITAL = 2, MONO = 4 };
struct Span {
  std::string text;
  int style;
};
struct Block {
  std::vector<Span> spans;
  int head = 0, indent = 0;
  bool code = false, rule = false;
  std::string mark;
};

struct Parser {
  std::vector<Block> out;
  Block cur;
  int bold = 0, ital = 0, mono = 0, quote = 0;
  std::vector<int> lists; // next number, or -1 for bullets
  bool comment = false;
  void flush()
  {
    for (auto& s : cur.spans) {
      if (s.text.find_first_not_of(" \r\n\t") != std::string::npos) {
        out.push_back(cur);
        cur.mark.clear();
        break;
      }
    }
    cur.spans.clear();
    cur.head = 0;
    cur.code = false;
    cur.indent = quote + (int)lists.size();
  }
  void add(const std::string& t)
  {
    cur.indent = quote + (int)lists.size();
    cur.spans.push_back({ t, (bold ? BOLD : 0) | (ital ? ITAL : 0)
                                 | (mono || cur.code ? MONO : 0) });
  }
  void html(const std::string& t)
  { // drop comments, keep tags
    std::string keep;
    for (size_t i = 0; i < t.size();) {
      if (!comment && t.compare(i, 4, "<!--") == 0) {
        comment = true;
        i += 2;
      } else if (comment && t.compare(i, 3, "-->") == 0) {
        comment = false;
        i += 3;
      } else {
        if (!comment) {
          keep += t[i];
        }
        i++;
      }
    }
    if (!keep.empty()) {
      add(keep);
    }
  }
};

static std::string entity(const std::string& e)
{
  static const std::map<std::string, std::string> named = {
    { "&amp;",    "&"      },
    { "&lt;",     "<"      },
    { "&gt;",     ">"      },
    { "&quot;",   "\""     },
    { "&apos;",   "'"      },
    { "&nbsp;",   "\u00a0" },
    { "&mdash;",  "—"      },
    { "&ndash;",  "–"      },
    { "&hellip;", "…"      },
    { "&copy;",   "©"      }
  };
  auto it = named.find(e);
  if (it != named.end()) {
    return it->second;
  }
  if (e.size() > 3 && e[1] == '#') {
    bool hex = e[2] == 'x' || e[2] == 'X';
    Uint32 cp = (Uint32)SDL_strtoul(
        e.c_str() + (hex ? 3 : 2), nullptr, hex ? 16 : 10);
    char buf[8] = { 0 };
    SDL_UCS4ToUTF8(cp, buf);
    return buf;
  }
  return e;
}

static int enterBlock(MD_BLOCKTYPE t, void* d, void* u)
{
  Parser& p = *(Parser*)u;
  p.flush();
  if (t == MD_BLOCK_QUOTE) {
    p.quote++;
  }
  if (t == MD_BLOCK_UL) {
    p.lists.push_back(-1);
  }
  if (t == MD_BLOCK_OL)
    p.lists.push_back((int)((MD_BLOCK_OL_DETAIL*)d)->start);
  if (t == MD_BLOCK_LI) {
    p.cur.mark
        = p.lists.back() < 0 ? "•" : std::to_string(p.lists.back()++) + ".";
  }
  if (t == MD_BLOCK_H)
    p.cur.head = ((MD_BLOCK_H_DETAIL*)d)->level;
  if (t == MD_BLOCK_CODE) {
    p.cur.code = true;
  }
  if (t == MD_BLOCK_HR) {
    Block b;
    b.rule = true;
    p.out.push_back(b);
  }
  return 0;
}
static int leaveBlock(MD_BLOCKTYPE t, void*, void* u)
{
  Parser& p = *(Parser*)u;
  p.flush();
  if (t == MD_BLOCK_QUOTE) {
    p.quote--;
  }
  if (t == MD_BLOCK_UL || t == MD_BLOCK_OL) {
    p.lists.pop_back();
  }
  return 0;
}
static int span(Parser& p, MD_SPANTYPE t, int n)
{
  if (t == MD_SPAN_STRONG) {
    p.bold += n;
  }
  if (t == MD_SPAN_EM) {
    p.ital += n;
  }
  if (t == MD_SPAN_CODE) {
    p.mono += n;
  }
  return 0;
}
static int enterSpan(MD_SPANTYPE t, void*, void* u)
{
  return span(*(Parser*)u, t, 1);
}
static int leaveSpan(MD_SPANTYPE t, void*, void* u)
{
  return span(*(Parser*)u, t, -1);
}
static int onText(MD_TEXTTYPE t, const MD_CHAR* s, MD_SIZE n, void* u)
{
  Parser& p = *(Parser*)u;
  std::string x(s, n);
  if (t == MD_TEXT_HTML) {
    p.html(x);
  } else if (t == MD_TEXT_BR) {
    p.add("\n");
  } else if (t == MD_TEXT_SOFTBR) {
    p.add(" ");
  } else if (t == MD_TEXT_ENTITY) {
    p.add(entity(x));
  } else if (t != MD_TEXT_NULLCHAR) {
    p.add(x);
  }
  return 0;
}

struct Item {
  TTF_Text* text;
  float x, y;
  float ux = 0, uw = 0;
};
enum State { PREP, SCROLL, PAUSE, FIN };

struct App {
  SDL_Window* win;
  SDL_Renderer* ren;
  TTF_TextEngine* engine;
  std::vector<Block> doc;
  std::map<std::pair<int, int>, TTF_Font*> fonts;
  std::vector<Item> items;
  TTF_Font* ui = nullptr;
  SDL_Texture *page = nullptr, *mip[3] = {};
  std::string dir;
  int outW = 0, outH = 0;
  float slide = 0, blur = 0, dim = 0; // animation state
  int size = 52, wpm = 150, words = 0, W = 0, H = 0, foot = 0;
  float travel = 1, first = 0, scale = 1;
  double pos = 0, elapsed = 0; // pos is the fraction of travel
  State state = PREP;

  TTF_Font* font(int style, float px)
  {
    auto key = std::make_pair(style, (int)std::lround(px));
    if (fonts.count(key)) {
      return fonts[key];
    }
    static const char* suffix[] = { "", "-Bold", "-Oblique", "-BoldOblique" };
    std::string name = "DejaVuSans";
    if (style & MONO) {
      name += std::string("Mono") + suffix[style & 3];
    } else {
      name += suffix[style & 3];
    }
    TTF_Font* f
        = TTF_OpenFont((dir + name + ".ttf").c_str(), (float)key.second);
    if (!f) {
      SDL_Log("Font error: %s", SDL_GetError());
      exit(1);
    }
    return fonts[key] = f;
  }
  float width(TTF_Font* f, const std::string& s)
  {
    int w = 0;
    TTF_GetStringSize(f, s.c_str(), s.size(), &w, nullptr);
    return (float)w;
  }
  void put(TTF_Font* f, const std::string& s, float x, float y, int tone)
  {
    TTF_Text* t = TTF_CreateText(engine, f, s.c_str(), s.size());
    if (!t) {
      return;
    }
    TTF_SetTextColor(t,
        tone == 2   ? 210
        : tone == 1 ? 202
                    : 175,
        tone == 2   ? 45
        : tone == 1 ? 41
                    : 32,
        tone == 2   ? 38
        : tone == 1 ? 35
                    : 28,
        255);
    items.push_back({ t, std::round(x), y }); // whole pixels stay sharp
  }

  void layout()
  {
    for (auto& i : items) {
      TTF_DestroyText(i.text);
    }
    items.clear();
    for (auto& f : fonts) {
      TTF_CloseFont(f.second);
    }
    fonts.clear();
    if (ui) {
      TTF_CloseFont(ui);
    }
    SDL_GetRenderOutputSize(ren, &W, &H);
    outW = W;
    outH = H;
    scale = SDL_GetWindowDisplayScale(win);
    if (scale <= 0) {
      scale = 1;
    }
    ui = TTF_OpenFont((dir + "DejaVuSans.ttf").c_str(), 16 * scale);
    if (!ui) {
      SDL_Log("Font error: %s", SDL_GetError());
      exit(1);
    }
    foot = (int)(36 * scale);
    H = std::max(1, H - foot);
    for (SDL_Texture** t : { &page, &mip[0], &mip[1], &mip[2] }) {
      if (*t) {
        SDL_DestroyTexture(*t);
      }
    }
    auto target = [&](int div) {
      SDL_Texture* t = SDL_CreateTexture(ren, SDL_PIXELFORMAT_RGBA8888,
          SDL_TEXTUREACCESS_TARGET, std::max(1, W / div), std::max(1, H / div));
      SDL_SetTextureScaleMode(t, SDL_SCALEMODE_LINEAR);
      return t;
    };
    page = target(1);
    for (int i = 0; i < 3; i++) {
      mip[i] = target(2 << i);
      SDL_SetTextureBlendMode(
          mip[i], i ? SDL_BLENDMODE_NONE : SDL_BLENDMODE_BLEND);
    }

    float px = size * scale * 4 / 3;
    const std::string sample
        = "the quick brown fox jumps over the lazy dog and runs";
    float chars = width(font(0, px), sample) / sample.size() * 65;
    float column = std::max(1.0f, std::min(chars, W * 0.92f)),
          left = (W - column) / 2;
    float y = 0, last = 0;
    bool started = false;
    words = 0;
    auto mid = [&](float h) {
      last = y + h / 2;
      if (!started) {
        first = last;
        started = true;
      }
    };
    // one indent level must fit the widest list marker
    float gap = px * 0.25f, step = px * 0.8f;
    for (auto& b : doc) {
      if (!b.mark.empty()) {
        step = std::max(step, width(font(0, px), b.mark) + gap);
      }
    }
    for (auto& b : doc) {
      float hs = b.head == 1 ? 1.3f
               : b.head == 2 ? 1.18f
               : b.head == 3 ? 1.08f
                             : 1;
      float bp = px * hs, lh = bp * 1.35f;
      if (b.rule) {
        TTF_Font* f = font(0, px);
        mid(lh);
        put(f, "* * *", (W - width(f, "* * *")) / 2, y, false);
        y += lh + px * 0.6f;
        continue;
      }
      float x0 = left + std::min(b.indent * step, column / 3), x = x0,
            right = left + column;
      if (!b.mark.empty()) {
        put(font(0, px), b.mark, x0 - width(font(0, px), b.mark) - gap, y,
            false);
      }
      std::vector<Span> word;
      bool used = false, space = false, counted = false;
      auto newline = [&] {
        mid(lh);
        y += lh;
        x = x0;
        used = space = false;
      };
      auto emit = [&] {
        if (word.empty()) {
          return;
        }
        float total = 0;
        for (auto& s : word) {
          total += width(font(s.style, bp), s.text);
        }
        float gap = space && x > x0 ? width(font(word[0].style, bp), " ") : 0;
        float lead = 0;
        if (x > x0 && x + gap + total > right) {
          newline();
        } else {
          x += gap;
          lead = gap;
        }
        for (auto& s : word) {
          TTF_Font* f = font(s.style, bp);
          std::string rest = s.text;
          while (!rest.empty()) {
            int w = 0;
            size_t n = 0;
            TTF_MeasureString(f, rest.c_str(), rest.size(),
                std::max(1, (int)(right - x)), &w, &n);
            if (n == 0) {
              if (x > x0) {
                newline();
                continue;
              }
              const char* c = rest.c_str();
              SDL_StepUTF8(&c, nullptr);
              n = c - rest.c_str();
            }
            std::string part = rest.substr(0, n);
            put(f, part, x, y, b.head ? 2 : (s.style & BOLD) ? 1 : 0);
            if (b.head == 1 || b.head == 2) {
              items.back().ux = std::round(x - lead);
              items.back().uw = std::round(width(f, part) + lead);
              lead = 0;
            }
            x += width(f, part);
            used = true;
            rest.erase(0, n);
            if (!rest.empty()) {
              newline();
            }
          }
        }
        word.clear();
        space = counted = false;
      };
      for (auto& s : b.spans) {
        int style = s.style | (b.head >= 3 ? ITAL : 0);
        for (char c : s.text) {
          if (c == '\r') {
            continue;
          }
          if (c == '\n') {
            emit();
            newline();
            continue;
          }
          if (!b.code && (c == ' ' || c == '\t')) {
            emit();
            space = true;
            continue;
          }
          if (!counted && !isspace((unsigned char)c)
              && (isalnum((unsigned char)c) || (c & 0x80))) {
            words++;
            counted = true;
          }
          if (b.code && (c == ' ' || c == '\t')) {
            counted = false;
          }
          if (word.empty() || word.back().style != style) {
            word.push_back({ "", style });
          }
          word.back().text
              += c == '\t' ? std::string("    ") : std::string(1, c);
        }
      }
      emit();
      if (used) {
        newline();
      }
      y += px * 0.6f;
    }
    travel = std::max(1.0f, last - first);
  }

  bool resized()
  {
    int w = 0, h = 0;
    SDL_GetRenderOutputSize(ren, &w, &h);
    float s = SDL_GetWindowDisplayScale(win);
    return w != outW || h != outH || (s > 0 && s != scale);
  }
  bool animating() const
  {
    return std::fabs(slide) * travel > 0.5f || blur != (state == PAUSE)
        || dim != (state == FIN);
  }
  void animate(float dt)
  {
    auto approach = [&](float v, float to) {
      return v < to ? std::min(to, v + dt / 0.15f)
                    : std::max(to, v - dt / 0.15f);
    };
    blur = approach(blur, state == PAUSE);
    dim = approach(dim, state == FIN);
    slide *= std::exp(-dt / 0.08f);
    if (std::fabs(slide) * travel <= 0.5f) {
      slide = 0;
    }
  }
  double total() const
  {
    return std::max(1, words) * 60.0 / wpm;
  }
  void prep()
  {
    state = PREP;
    pos = elapsed = 0;
  }
  void finish()
  {
    state = FIN;
    pos = 1;
  }
  void forward()
  {
    if (state == PREP) {
      state = SCROLL;
    } else if (state == FIN) {
      prep();
    } else if (pos + H / 2.0 / travel > 1) {
      finish();
    } else {
      pos += H / 2.0 / travel;
    }
  }
  void back()
  {
    double step = H / 2.0 / travel;
    if (state == PREP) {
      return;
    }
    if (state == FIN) {
      state = SCROLL;
      pos = std::max(0.0, 1 - step);
    } else if (pos - step < 0) {
      prep();
    } else {
      pos -= step;
    }
  }
  void adjust(int n, bool speed)
  {
    if (speed) {
      wpm = std::clamp(wpm + 10 * n, 50, 200);
    } else {
      size = std::clamp(size + 4 * n, 12, 100);
      layout();
    }
  }

  static std::string clock(double s)
  {
    char b[32];
    SDL_snprintf(b, sizeof b, "%d:%02d", (int)s / 60, (int)s % 60);
    return b;
  }
  void label(const std::string& s, bool alignRight)
  {
    TTF_Text* t = TTF_CreateText(engine, ui, s.c_str(), s.size());
    TTF_SetTextColor(t, 175, 32, 28, 255);
    TTF_DrawRendererText(t,
        std::round(alignRight ? W - width(ui, s) - 12 * scale : 12 * scale),
        std::round(H + 4 * scale));
    TTF_DestroyText(t);
  }
  void draw()
  {
    SDL_SetRenderTarget(ren, page);
    SDL_SetRenderDrawColor(ren, 0, 0, 0, 255);
    SDL_RenderClear(ren);
    float offset = H / 2.0f - first - (float)((pos + slide) * travel);
    for (auto& i : items) {
      float y = i.y + offset;
      if (y < H && y > -size * scale * 4) {
        TTF_DrawRendererText(i.text, i.x, std::round(y));
        if (i.uw > 0) {
          TTF_Font* f = TTF_GetTextFont(i.text);
          float underline_offset = std::max(1.0f, std::round(size * scale / 4));
          float underline_height = underline_offset / 3;
          SDL_FRect line { i.ux,
            std::round(y) + TTF_GetFontAscent(f) + underline_offset, i.uw,
            underline_height };
          SDL_SetRenderDrawColor(ren, 210, 45, 38, 255);
          SDL_RenderFillRect(ren, &line);
        }
      }
    }
    if (blur > 0) {
      SDL_SetTextureAlphaMod(mip[0], 255);
      auto copy = [&](SDL_Texture* from, SDL_Texture* to) {
        SDL_SetRenderTarget(ren, to);
        SDL_RenderTexture(ren, from, nullptr, nullptr);
      };
      copy(page, mip[0]);
      copy(mip[0], mip[1]);
      copy(mip[1], mip[2]);
      copy(mip[2], mip[1]);
      copy(mip[1], mip[0]);
    }
    SDL_SetRenderTarget(ren, nullptr);
    SDL_SetRenderDrawColor(ren, 0, 0, 0, 255);
    SDL_RenderClear(ren);
    SDL_FRect area { 0, 0, (float)W, (float)H };
    SDL_RenderTexture(ren, page, nullptr, &area);
    if (blur > 0) {
      SDL_SetTextureAlphaMod(mip[0], (Uint8)(blur * 255));
      SDL_RenderTexture(ren, mip[0], nullptr, &area);
    }
    if (dim > 0) {
      SDL_SetRenderDrawBlendMode(ren, SDL_BLENDMODE_BLEND);
      SDL_SetRenderDrawColor(ren, 0, 0, 0, (Uint8)(dim * 100));
      SDL_RenderFillRect(ren, &area);
    }
    label(std::to_string(wpm) + " WPM", false);
    label(clock(elapsed) + " / " + clock(elapsed + (1 - pos) * total() + 1e-6),
        true); // epsilon stops flicker
    SDL_FRect bar { 0, H + foot - 5 * scale, (float)(W * (pos + slide)),
      5 * scale };
    SDL_SetRenderDrawColor(ren, 175, 32, 28, 255);
    SDL_RenderFillRect(ren, &bar);
    SDL_RenderPresent(ren);
  }
};

int main(int argc, char** argv)
{
  App a;
  const char* path = nullptr;
  bool ok = true;
  for (int i = 1; i < argc; i++) {
    std::string s = argv[i];
    if ((s == "--font-size" || s == "--wpm") && i + 1 < argc) {
      int v = SDL_atoi(argv[++i]);
      ok = ok && v > 0;
      if (s == "--wpm") {
        a.wpm = std::clamp(v, 50, 200);
      } else {
        a.size = std::clamp(v, 12, 100);
      }
    } else if (!path && s.rfind("--", 0) != 0) {
      path = argv[i];
    } else {
      ok = false;
    }
  }
  if (!ok || !path) {
    SDL_Log("usage: kaukana FILE [--font-size SIZE] [--wpm RATE]");
    return 2;
  }

  size_t len = 0;
  char* src = (char*)SDL_LoadFile(path, &len);
  if (!src) {
    SDL_Log("%s", SDL_GetError());
    return 1;
  }
  Parser p;
  MD_PARSER md { 0, 0, enterBlock, leaveBlock, enterSpan, leaveSpan, onText,
    nullptr, nullptr };
  md_parse(src, (MD_SIZE)len, &md, &p);
  p.flush();
  SDL_free(src);
  a.doc = p.out;

#ifdef SDL_PLATFORM_LINUX
  // prefer native Wayland: XWayland windows are blurry on scaled outputs
  SDL_SetHint(SDL_HINT_VIDEO_DRIVER, "wayland,x11");
#endif
  if (!SDL_Init(SDL_INIT_VIDEO) || !TTF_Init()
      || !SDL_CreateWindowAndRenderer("kaukana", 1000, 700,
          SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY, &a.win,
          &a.ren)) {
    SDL_Log("%s", SDL_GetError());
    return 1;
  }
  SDL_SetRenderVSync(a.ren, 1);
  a.engine = TTF_CreateRendererTextEngine(a.ren);
  a.dir = std::string(SDL_GetBasePath()) + "fonts/";
  a.layout();

  bool run = true, speedMode = false;
  float wheel = 0;
  Uint64 last = SDL_GetTicksNS();
  bool cursorShown = true;
  Uint64 lastActive = SDL_GetTicksNS();
  while (run) {
    Uint64 now = SDL_GetTicksNS();
    if (a.resized()) {
      a.layout();
    }
    double dt = (now - last) / 1e9;
    if (a.state == SCROLL) {
      a.elapsed += dt;
      a.pos += dt / a.total();
      if (a.pos >= 1) {
        a.finish();
      }
    }
    a.animate((float)std::min(dt, 0.05));
    last = now;
    a.draw();

    SDL_Event e;
    bool have;
    if (a.state == SCROLL || a.animating()) {
      if (SDL_GetTicksNS() - now < 4000000) {
        SDL_Delay(8); // vsync not blocking
      }
      have = SDL_PollEvent(&e);
    } else {
      have = SDL_WaitEventTimeout(&e, 250); // also catches late resizes
      last = SDL_GetTicksNS();
    }
    double before = a.pos;
    for (; have; have = SDL_PollEvent(&e)) {
      bool shift = SDL_GetModState() & SDL_KMOD_SHIFT;
      if (e.type == SDL_EVENT_MOUSE_MOTION) {
        lastActive = SDL_GetTicksNS();
        if (!cursorShown) {
          SDL_ShowCursor();
          cursorShown = true;
        }
      }
      if (e.type == SDL_EVENT_QUIT) {
        run = false;
      } else if (e.type == SDL_EVENT_MOUSE_BUTTON_DOWN) {
        if (e.button.button == SDL_BUTTON_LEFT) {
          a.forward();
        }
        if (e.button.button == SDL_BUTTON_RIGHT) {
          a.back();
        }
        if (e.button.button == SDL_BUTTON_MIDDLE) {
          speedMode = !speedMode;
        }
      } else if (e.type == SDL_EVENT_MOUSE_WHEEL) {
        // some systems turn Shift+wheel into horizontal
        // scrolling
        wheel += e.wheel.y != 0 ? e.wheel.y : (shift ? -e.wheel.x : 0);
        int n = (int)wheel;
        wheel -= n;
        if (n) {
          a.adjust(n, speedMode != shift);
        }
      } else if (e.type == SDL_EVENT_KEY_DOWN) {
        SDL_Keycode k = e.key.key;
        if (k == SDLK_EQUALS || k == SDLK_PLUS || k == SDLK_KP_PLUS) {
          a.adjust(1, speedMode != shift);
        } else if (k == SDLK_MINUS || k == SDLK_KP_MINUS) {
          a.adjust(-1, speedMode != shift);
        } else if (e.key.repeat) {
          continue;
        } else if (k == SDLK_RETURN || k == SDLK_KP_ENTER || k == SDLK_J
                   || k == SDLK_L || k == SDLK_DOWN || k == SDLK_RIGHT) {
          a.forward();
        } else if (k == SDLK_BACKSPACE || k == SDLK_K || k == SDLK_H
                   || k == SDLK_UP || k == SDLK_LEFT) {
          a.back();
        } else if (k == SDLK_P || k == SDLK_SPACE) {
          if (a.state == SCROLL) {
            a.state = PAUSE;
          } else if (a.state == PAUSE) {
            a.state = SCROLL;
          }
        } else if (k == SDLK_Q || k == SDLK_ESCAPE) {
          run = false;
        } else if (k == SDLK_R) {
          a.prep();
        } else if (k == SDLK_F) {
          SDL_SetWindowFullscreen(
              a.win, !(SDL_GetWindowFlags(a.win) & SDL_WINDOW_FULLSCREEN));
        }
      }
    }
    a.slide += (float)(before - a.pos); // ease into any jump
    if (cursorShown && SDL_GetTicksNS() - lastActive > 500000000ull) {
      SDL_HideCursor();
      cursorShown = false;
    }
  }
  TTF_Quit();
  SDL_Quit();
  return 0;
}
