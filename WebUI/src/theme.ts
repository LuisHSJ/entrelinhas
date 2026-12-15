// The app's own theme (Configurações › Geral › Aparência): follow Windows, or stay light or dark.
// The stylesheet keys a forced theme on html.theme-light / html.theme-dark; with neither class it
// follows prefers-color-scheme. On Windows the host adds the class before the page paints; this
// applies a change at once and covers the browser preview.

export type AppTheme = "system" | "light" | "dark";

export const APP_THEMES: readonly { id: AppTheme; label: string }[] = [
  { id: "system", label: "Sistema" },
  { id: "light", label: "Claro" },
  { id: "dark", label: "Escuro" },
];

export function asAppTheme(raw: string | null | undefined): AppTheme {
  return raw === "light" || raw === "dark" ? raw : "system";
}

export function applyAppTheme(theme: AppTheme, root: HTMLElement = document.documentElement): void {
  root.classList.toggle("theme-light", theme === "light");
  root.classList.toggle("theme-dark", theme === "dark");
}
