import { startGlide } from './glide';
import './home.css';
import { startBar, startLinks } from './navigation';
import { showGitHubLinks, showHubLinks, showRailwayLink } from './page';

/** Fill this in once the repository is public. Every GitHub link on the page then appears. */
const GITHUB = '';

/** The template from `docs/railway-template.md`, such as https://railway.com/new/template/abc123. */
const RAILWAY = '';

showGitHubLinks(GITHUB);
showRailwayLink(RAILWAY);
// Set when the page is built, see `.github/workflows/homepage.yml`.
showHubLinks(import.meta.env.VITE_HUB_URL ?? '');
startBar();
startLinks();
startGlide();
