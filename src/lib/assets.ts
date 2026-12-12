import { convertFileSrc } from "@tauri-apps/api/core";

/**
 * Converts an absolute local file path (inside an installed theme/pet pack) into a URL the
 * webview can load through the Tauri asset protocol. Falls back to the raw path outside Tauri
 * (unit tests / browser preview) so components still render deterministically.
 */
export function toAssetUrl(path: string | null | undefined): string {
  if (!path) return "";
  try {
    return convertFileSrc(path);
  } catch {
    return path;
  }
}

/** Joins a pack folder with a manifest-relative path using forward slashes. */
export function joinPackPath(dir: string, rel: string): string {
  const base = dir.replace(/[\\/]+$/, "");
  const sep = base.includes("\\") && !base.includes("/") ? "\\" : "/";
  return `${base}${sep}${rel.split("/").join(sep)}`;
}

/**
 * Rewrites relative `url("...")` references in sanitized theme CSS so they point at files
 * inside the installed pack folder via the asset protocol.
 */
export function resolveThemeCssUrls(css: string, dir: string): string {
  return css.replace(/url\("([^"]*)"\)/g, (match, rel: string) => {
    if (!rel || /^data:/i.test(rel) || /^[a-z]+:/i.test(rel)) {
      return match;
    }
    return `url("${toAssetUrl(joinPackPath(dir, rel))}")`;
  });
}
