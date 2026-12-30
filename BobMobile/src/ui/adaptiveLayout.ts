/** Use the current app window, so folding and rotation update the layout in place. */
export function chatLayout(width: number, height: number, fontScale = 1) {
  const expanded = Number.isFinite(width) && Number.isFinite(height) && width >= 640 && height >= 420 && fontScale < 1.6
  return { expanded, sidebarWidth: width >= 900 ? 280 : 232, contentMaxWidth: 880 }
}
