import { startGlide } from './glide';
import './home.css';
import { showGitHubLinks, startPrice } from './page';

/** Fill this in once the repository is public. Every GitHub link on the page then appears. */
const GITHUB = '';

showGitHubLinks(GITHUB);
startPrice();
startGlide();
