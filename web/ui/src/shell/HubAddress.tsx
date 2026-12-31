import { Banner } from '../components/display';
import { Checkbox, TextField } from '../components/fields';

/** Asks where Hub is. The checkbox shows up when the server refused an address over http. */
export function HubAddress(props: {
  value: string;
  onChange: (value: string) => void;
  notEncrypted: boolean;
  accepted: boolean;
  onAccept: (accepted: boolean) => void;
}) {
  return (
    <>
      {props.notEncrypted && (
        <Banner tone="warning" title="That address is not encrypted.">
          Use one that starts with https, or agree below.
        </Banner>
      )}
      <TextField
        label="Address of Polder Hub"
        hint="As in the browser, such as https://hub.acme.example."
        value={props.value}
        onChange={(event) => props.onChange(event.target.value)}
        inputMode="url"
        autoCapitalize="none"
        autoComplete="off"
        spellCheck={false}
        required
      />
      {props.notEncrypted && (
        <Checkbox
          label="Use this address without encryption"
          hint="Whoever can see the traffic between the two servers can then sign in as anybody. Only do this on a network that you trust."
          checked={props.accepted}
          onChange={(event) => props.onAccept(event.target.checked)}
        />
      )}
    </>
  );
}
