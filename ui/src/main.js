import { mount } from "svelte";
import "./app.css";
import "./mac.css";
import App from "./App.svelte";

// The macOS build shows the page with the look of a Mac app (mac.css).
if (/Macintosh/.test(navigator.userAgent)) document.documentElement.classList.add("mac");

export default mount(App, { target: document.getElementById("app") });
