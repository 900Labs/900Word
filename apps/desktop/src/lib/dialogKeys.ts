import { isCompositionKeydown, isDialogTab } from './keyboardShortcuts';

// Include buttons even when the OS keyboard preference would skip them.
export function navigateDialog(event: KeyboardEvent) {
  if (isCompositionKeydown(event) || !isDialogTab(event)) return;
  const dialog = event.currentTarget as HTMLDialogElement;
  const controls = Array.from(dialog.querySelectorAll<HTMLElement>(
    'input:enabled, select:enabled, textarea:enabled, button:enabled:not([tabindex="-1"])'
  ));
  const index = controls.indexOf(document.activeElement as HTMLElement);
  event.preventDefault();
  const next = index < 0 ? (event.shiftKey ? controls.length - 1 : 0)
    : (index + (event.shiftKey ? -1 : 1) + controls.length) % controls.length;
  const control = controls[next];
  control?.focus({ preventScroll: true });
  control?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}
