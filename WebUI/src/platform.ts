// Which desktop the UI is running on, and the words that change with it.
//
// The macOS app is the reference; Windows is detected from the class the
// WebView2 host injects (`html.platform-win`), from `?platform=win` (preview),
// or from a Windows user agent. Anything else (macOS, jsdom, Linux previews)
// keeps the Mac copy, so tests and the Mac app never change wording.

export function isWindowsPlatform(): boolean {
  if (typeof document !== "undefined" && document.documentElement?.classList.contains("platform-win")) return true;
  if (typeof location !== "undefined" && new URLSearchParams(location.search).get("platform") === "win") return true;
  if (typeof navigator === "undefined") return false;
  const uaPlatform = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform ?? "";
  return /^windows$/i.test(uaPlatform) || /^win/i.test(navigator.platform ?? "") || /Windows NT/.test(navigator.userAgent ?? "");
}

/** Pick the Mac or the Windows variant of a value. */
export function byPlatform<T>(mac: T, win: T): T {
  return isWindowsPlatform() ? win : mac;
}

// Entrelinhas: the UI is pt-BR only. These helpers return Portuguese words that fit after a
// preposition ("no {thisDevice()}", "em {thisDevice()}", "um novo {deviceName()}").

/** "Mac" or "computador", for copy like "seu computador". */
export const deviceName = () => byPlatform("Mac", "computador");
/** "seu Mac" / "seu computador" (reads well after em/no/de: "no seu computador"). */
export const thisDevice = () => `seu ${deviceName()}`;
/** "Finder" / "Explorador de Arquivos". */
export const fileManagerName = () => byPlatform("Finder", "Explorador de Arquivos");
/** "Mostrar no Finder" / "Mostrar no Explorador de Arquivos". */
export const revealLabel = () => `Mostrar no ${fileManagerName()}`;
/** "Ajustes do Sistema" / "Configurações do Windows". */
export const systemSettingsName = () => byPlatform("Ajustes do Sistema", "Configurações do Windows");
/** "barra de menus" / "bandeja do sistema". */
export const menuBarName = () => byPlatform("barra de menus", "bandeja do sistema");

/** Rewrite Mac-only phrases in copy that comes from shared strings (English from the backend,
 *  or Portuguese written for the Mac). Mac text passes through untouched. */
export function localizeCopy(text: string): string {
  if (!isWindowsPlatform()) return text;
  return text
    .replace(/\bthis Mac\b/g, "this PC")
    .replace(/\byour Mac\b/g, "your PC")
    .replace(/\bthe Mac\b/g, "the PC")
    .replace(/\bin Finder\b/g, "in File Explorer")
    .replace(/\bSystem Settings\b/g, "Windows Settings")
    .replace(/\bmenu bar\b/g, "system tray")
    .replace(/\bMenu bar\b/g, "System tray")
    .replace(/\b([Nn])este Mac\b/g, "$1este computador")
    .replace(/\b([Ee])ste Mac\b/g, "$1ste computador")
    .replace(/\b([Ss])eu Mac\b/g, "$1eu computador")
    .replace(/\b([Nn])o Mac\b/g, "$1o computador")
    .replace(/\b([Dd])o Mac\b/g, "$1o computador")
    .replace(/\b([Oo]) Mac\b/g, "$1 computador")
    .replace(/\bno Finder\b/g, "no Explorador de Arquivos")
    .replace(/\bAjustes do Sistema\b/g, "Configurações do Windows")
    .replace(/\bbarra de menus\b/g, "bandeja do sistema")
    .replace(/\bBarra de menus\b/g, "Bandeja do sistema")
    .replace(/\bmacOS\b/g, "Windows")
    .replace(/⌘/g, "Ctrl+");
}

/** Shortcut text for a primary-modifier chord: "⌘K" on Mac, "Ctrl+K" on Windows. */
export function modShortcut(key: string): string {
  return byPlatform(`⌘${key}`, `Ctrl+${key}`);
}

/** The window chrome bridge the Windows host installs (minimize / maximize / close / system menu). */
export type WinChromeAction = "minimize" | "maximize" | "close" | "sysmenu";
export function winChrome(action: WinChromeAction) {
  (window as unknown as { __resonantWinChrome?: (a: WinChromeAction) => void }).__resonantWinChrome?.(action);
}
export function reportWinMaxRect(rect: { x: number; y: number; width: number; height: number } | null) {
  (window as unknown as {
    __resonantWinChromeRect?: (r: { x: number; y: number; width: number; height: number }) => void;
  }).__resonantWinChromeRect?.(rect ?? { x: 0, y: 0, width: 0, height: 0 });
}
