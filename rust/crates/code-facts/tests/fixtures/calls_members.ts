import { api } from './api';

const client = api.createClient();
const data = client.load("/users");
const first = data.items[0];
const label = first.profile?.displayName;
const created = new Widget(data, client);
client.manager.update(first.id, label);
function runWidget(widget: Widget): void {
  widget.start();
  const nested = widget.manager?.current?.report(data);
  return;
}
