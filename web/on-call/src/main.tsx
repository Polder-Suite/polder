import { startApp } from '@polder/ui';
import './app.css';
import { nav, routes } from './routes';

startApp({ product: 'oncall', productName: 'On-call', nav, routes });
