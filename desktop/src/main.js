import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'
import ShareBar from './ShareBar.svelte'
// The same page serves the small "You are sharing" window above other windows.
const bar = window.__TETHERLINK_BAR__ === 'share'
mount(bar ? ShareBar : App, { target: document.body })
