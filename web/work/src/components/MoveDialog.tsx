/** Moving a card without dragging: pick the status and the place. */
import { useState, type FormEvent } from 'react';
import { Dialog, Select } from '@polder/ui';
import { targetAt, type Board, type Card, type Target } from '../board';
import { Actions } from '../parts';

export function MoveDialog({ board, card, onClose, onMove }: {
  /** What is shown, so that the places are cards you can see. */
  board: Board;
  card: Card;
  onClose: () => void;
  onMove: (target: Target, column: string, place: number) => void;
}) {
  const [status, setStatus] = useState(card.status_id);
  const [typedPlace, setPlace] = useState<string>();
  const column = board.columns.find((other) => other.id === status) ?? board.columns[0]!;
  const others = column.items.filter((other) => other.key !== card.key);
  const own = column.items.findIndex((other) => other.key === card.key);
  // A place is the card it comes after, so it stays right when the board is read again.
  const current = own > 0 ? column.items[own - 1]!.key : own === 0 ? '' : (others.at(-1)?.key ?? '');
  const place = typedPlace !== undefined && (typedPlace === '' || others.some((o) => o.key === typedPlace)) ? typedPlace : current;
  const index = others.findIndex((other) => other.key === place) + 1;

  function submit(event: FormEvent) {
    event.preventDefault();
    if (column.id !== card.status_id || index !== own) onMove(targetAt(column.id, others, index), column.name, index + 1);
    onClose();
  }

  return (
    <Dialog open title={`Move ${card.key}`} onClose={onClose}>
      <form className="pl-stack" onSubmit={submit}>
        <p className="wk-wrap">{card.title}</p>
        <Select
          label="Status"
          value={column.id}
          onChange={(event) => {
            setStatus(event.target.value);
            setPlace(undefined);
          }}
          options={board.columns.map((other) => ({ value: other.id, label: other.name }))}
        />
        <Select label="Place" value={place} onChange={(event) => setPlace(event.target.value)}>
          <option value="">At the top</option>
          {others.map((other, position) => (
            <option key={other.key} value={other.key}>
              {position === others.length - 1 && !column.more ? 'At the bottom, after' : 'After'} {other.key}: {other.title}
            </option>
          ))}
        </Select>
        <Actions label="Move" onCancel={onClose} />
      </form>
    </Dialog>
  );
}
