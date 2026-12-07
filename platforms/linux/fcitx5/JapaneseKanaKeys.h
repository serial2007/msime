#pragma once

#include <array>
#include <string_view>

namespace msime::linux_host {

struct JapaneseKanaKey {
  std::string_view spelling;
  char punctuation = 0;
  char voicing = 0;
};

inline JapaneseKanaKey japanese_kana_key(unsigned xkb, bool shift) {
  using Keys = std::string_view;
  constexpr std::array<Keys, 12> number{"nu", "fu", "a", "u", "e", "o", "ya", "yu", "yo", "wa", "ho", "he"};
  constexpr std::array<Keys, 12> shifted{"nu", "fu", "la", "lu", "le", "lo", "lya", "lyu", "lyo", "wo", "ho", "wo"};
  constexpr std::array<Keys, 10> top{"ta", "te", "i", "su", "ka", "nn", "na", "ni", "ra", "se"};
  constexpr std::array<Keys, 11> home{"chi", "to", "shi", "ha", "ki", "ku", "ma", "no", "ri", "re", "ke"};
  constexpr std::array<Keys, 10> bottom{"tsu", "sa", "so", "hi", "ko", "mi", "mo", "ne", "ru", "me"};
  if (xkb >= 10 && xkb <= 21) return {(shift ? shifted : number)[xkb - 10]};
  if (xkb >= 24 && xkb <= 33) return {shift && xkb == 26 ? "li" : top[xkb - 24]};
  if (xkb >= 38 && xkb <= 48) return {home[xkb - 38]};
  if (xkb >= 52 && xkb <= 61) {
    if (shift && xkb >= 59) return {{}, ",./"[xkb - 59]};
    return {shift && xkb == 52 ? "ltu" : bottom[xkb - 52]};
  }
  switch (xkb) {
  case 34: return {{}, 0, 1};
  case 35: return shift ? JapaneseKanaKey{{}, '['} : JapaneseKanaKey{{}, 0, 2};
  case 51: return shift ? JapaneseKanaKey{{}, ']'} : JapaneseKanaKey{"mu"};
  case 97: return {"ro"}; // KEY_RO (89) plus the XKB offset.
  case 132: return {"-"}; // KEY_YEN (124) plus the XKB offset.
  default: return {};
  }
}

} // namespace msime::linux_host
