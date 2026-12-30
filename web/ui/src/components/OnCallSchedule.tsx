import './OnCallSchedule.css';

export interface Shift {
  /** `null` when nobody is on call. */
  person: string | null;
  /** How many of the days it covers. It can be part of a day. */
  days: number;
  now?: boolean;
  /** Someone takes over from the rotation. Marked with a border and a word. */
  override?: boolean;
  color?: 'violet' | 'orange';
}

export interface OnCallScheduleProps {
  /** Heading of the first column. */
  label?: string;
  days: string[];
  rows: { name: string; shifts: Shift[] }[];
}

/** The columns of each shift, when a day has `unit` columns. */
function spans(shifts: Shift[], unit: number): number[] {
  let days = 0;
  let column = 0;
  return shifts.map((shift) => {
    days += shift.days;
    // Rounding the end and not the length keeps the row as wide as the others.
    const end = Math.max(column + 1, Math.round(days * unit));
    const span = end - column;
    column = end;
    return span;
  });
}

export function OnCallSchedule({ label = 'Schedule', days, rows }: OnCallScheduleProps) {
  const whole = rows.every((row) => row.shifts.every((shift) => Number.isInteger(shift.days)));
  const unit = whole ? 1 : 24;
  return (
    <div className="pl-scroll" tabIndex={0} role="group" aria-label={label}>
      <table className="pl-sched">
        {unit > 1 && (
          <colgroup>
            <col className="pl-sched__label" />
            <col span={days.length * unit} />
          </colgroup>
        )}
        <thead>
          <tr>
            <th scope="col">{label}</th>
            {days.map((day) => (
              <th key={day} scope="col" colSpan={unit}>
                {day}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => {
            const widths = spans(row.shifts, unit);
            return (
              <tr key={row.name}>
                <th scope="row">{row.name}</th>
                {row.shifts.map((shift, index) => {
                  const look = shift.person === null ? 'gap' : shift.now ? 'now' : shift.color;
                  const classes = ['pl-shift', look && `pl-shift--${look}`, shift.override && 'pl-shift--override'];
                  const text = `${shift.person ?? 'Nobody'}${shift.override ? ', override' : ''}${shift.now ? ', now' : ''}`;
                  return (
                    <td key={index} colSpan={widths[index]}>
                      <span className={classes.filter(Boolean).join(' ')} title={text}>
                        {text}
                      </span>
                    </td>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
