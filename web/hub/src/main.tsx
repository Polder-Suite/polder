import { startApp } from '@polder/ui';
import { gates, nav, routes } from './routes';

startApp({ product: 'hub', productName: 'Hub', nav, routes, gates });
