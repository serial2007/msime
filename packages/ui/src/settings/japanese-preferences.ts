export type JapanesePreeditStyle = "kana" | "romaji" | "segmented";

export type JapanesePreferences = {
  jis_kana?: boolean;
  edit_unit?: "kana" | "romaji";
  input_preedit?: JapanesePreeditStyle;
  candidate_preedit?: JapanesePreeditStyle;
  enter?: "original" | "displayed";
};

export const japanesePreeditOptions = [
  { value: "kana" as const, label: "假名（默认）" },
  { value: "romaji" as const, label: "连续罗马字" },
  { value: "segmented" as const, label: "带分隔符的罗马字" },
];
