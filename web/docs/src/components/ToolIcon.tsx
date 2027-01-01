/** The signs on the buttons of the editor that no other screen has. */
const PATHS = {
  bullets: 'M8 5h9M8 10h9M8 15h9M3.5 5h.01M3.5 10h.01M3.5 15h.01',
  numbers: 'M9 5h8M9 10h8M9 15h8M3 4l1.5-1v4M3 12.5c.5-1 2.5-1 2.5 0S3 15 3 16h2.5',
  tasks: 'M3 5l1.5 1.5L7 4M3 13l1.5 1.5L7 12M10 5h7M10 13h7',
  quote: 'M4 4v12M8 6h9M8 10h9M8 14h6',
  code: 'M7 6l-4 4 4 4M13 6l4 4-4 4',
  table: 'M3 4h14v12H3zM3 8h14M10 8v8',
  divider: 'M3 10h14M6 5h8M6 15h8',
  undo: 'M7 5L3 9l4 4M3 9h9a5 5 0 0 1 0 10h-2',
  redo: 'M13 5l4 4-4 4M17 9H8a5 5 0 0 0 0 10h2',
};

export type ToolIconName = keyof typeof PATHS;

export function ToolIcon({ name }: { name: ToolIconName }) {
  return (
    <svg
      className="pl-icon"
      width={18}
      height={18}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
