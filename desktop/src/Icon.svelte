<script>
  let { name, size = 20 } = $props()
  const P = {
    chat: 'M4 5h16v11H9l-5 4z', video: 'M3 7h12v10H3zM15 10.500l6-3.500v10l-6-3.500', videooff: 'M3 7h12v10H3zM15 10.500l6-3.500v10l-6-3.500M3 3l18 18',
    lock: 'M6 11h12v9H6zM8.500 11V8a3.500 3.500 0 0 1 7 0v3', screen: 'M3 4h18v12H3zM8 20h8M12 16v4', full: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5', plus: 'M12 5v14M5 12h14', phone: 'M6 3h4l1.5 5L9 9.5a12 12 0 0 0 5.500 5.500L16 12.500l5 1.500v4a2 2 0 0 1-2 2A15 15 0 0 1 4 5a2 2 0 0 1 2-2z',
    bell: 'M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4', gear: 'M4 7h9M17 7h3M4 17h3M11 17h9M15 4.500a2.500 2.500 0 1 0 0 5 2.500 2.500 0 1 0 0-5M9 14.500a2.500 2.500 0 1 0 0 5 2.500 2.500 0 1 0 0-5',
    search: 'M11 4a7 7 0 1 0 0 14 7 7 0 1 0 0-14M16 16l5 5', edit: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4', send: 'M4 12l16-8-6 16-3-7z',
    mic: 'M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3M5 11a7 7 0 0 0 14 0M12 18v3', micoff: 'M9 6a3 3 0 0 1 6 0v5M9 9v2a3 3 0 0 0 4 2.800M5 11a7 7 0 0 0 11 5.700M12 18v3M3 3l18 18',
    keypad: 'M5 5h2v2H5zM11 5h2v2h-2zM17 5h2v2h-2zM5 11h2v2H5zM11 11h2v2h-2zM17 11h2v2h-2zM5 17h2v2H5zM11 17h2v2h-2zM17 17h2v2h-2z',
    speaker: 'M4 9h4l5-4v14l-5-4H4zM16.500 8.500a5 5 0 0 1 0 7M19 6a8.500 8.500 0 0 1 0 12', pause: 'M8 5v14M16 5v14', back: 'M8 5h12v14H8l-5-7zM11 9.500l5 5M16 9.500l-5 5',
    in: 'M18 6L7 17M7 9v8h8', out: 'M6 18L17 7M9 7h8v8', missed: 'M4 8l7 7 9-9M4 13V8h5', block: 'M12 4a8 8 0 1 0 0 16 8 8 0 1 0 0-16M6.500 6.500l11 11',
    wifi: 'M3 9a13 13 0 0 1 18 0M6 12.500a8.500 8.500 0 0 1 12 0M9 16a4 4 0 0 1 6 0M12 19.500v.1', bt: 'M7 7l10 10-5 4V3l5 4L7 17', shield: 'M12 3l8 3v6c0 5-4 8-8 9-4-1-8-4-8-9V6z', x: 'M6 6l12 12M18 6L6 18', plus: 'M12 5v14M5 12h14', dots: 'M5 12h.01M12 12h.01M19 12h.01', check: 'M4 12l5 5L20 6', trash: 'M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3', laptop: 'M5 6h14v9H5zM3 18h18', phonebox: 'M8 3h8v18H8zM11 18h2', star: 'M12 4l2.500 5.200 5.700.8-4.100 4 1 5.700L12 17l-5.100 2.700 1-5.700-4.100-4 5.700-.8z', hand: 'M8 13V6a1.500 1.500 0 0 1 3 0v5M11 11V4.500a1.500 1.500 0 0 1 3 0V11M14 11V6a1.500 1.500 0 0 1 3 0v7c0 4-3 7-6.500 7S5 17.500 4 15l-1.500-3a1.500 1.500 0 0 1 2.600-1.500L8 13', pin: 'M9 3h6l-1 6 4 4H6l4-4zM12 13v8', link: 'M10 14a4 4 0 0 0 5.700 0l3-3a4 4 0 0 0-5.700-5.700l-1 1M14 10a4 4 0 0 0-5.700 0l-3 3a4 4 0 0 0 5.700 5.700l1-1', grid: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z', people: 'M9 5a3.500 3.500 0 1 0 0 7 3.500 3.500 0 1 0 0-7M3 20a6 6 0 0 1 12 0M16 5.500a3.500 3.500 0 0 1 0 6M18 14.500a6 6 0 0 1 3 5.500', clip: 'M20 11l-8.500 8.500a5 5 0 0 1-7-7L13 4a3.300 3.300 0 0 1 4.700 4.700l-8.500 8.500a1.700 1.700 0 0 1-2.400-2.400L14 7.500',
  }
</script>
<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={P[name]} /></svg>
