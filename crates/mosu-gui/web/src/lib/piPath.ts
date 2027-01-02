// Only inspect this draft. Never turn paths from assistant/tool messages into grants.
export function draftFile(text: string): string | undefined {
  const quoted = text.match(/[`"“]((?:\/|[A-Za-z]:[\\/])[^\r\n"`”]+)[`"”]/u);
  if (quoted) return quoted[1];
  return text.match(
    /(?<![\w:/])((?:\/|[A-Za-z]:[\\/])[^\s"'<>，。！？；：`]+?\.(?:md|txt|csv|tsv|jsonl?|log|toml|ya?ml|rs|py|tsx?|jsx?|html|css))(?=$|[\s，。！？；：,;!?)）])/iu
  )?.[1];
}
