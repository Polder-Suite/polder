import { startApp } from '@polder/ui';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, gates, nav, routes } from './routes';

startApp({ product: 'hub', productName: 'Hub', nav, routes, account, door: HubDoor, entrances, gates });
