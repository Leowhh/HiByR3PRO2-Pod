"""Count whole frame log records strictly within injector motion in V3.

The baseline has no event or pan timestamps. A byte offset identifies
what was logged by stat() time. It cannot establish an ioctl return time,
physical presentation or an input-to-display correspondence.
"""
import re

from fb_layout import visible_pixels


FRAME = re.compile(rb"^frame (\d+) t=(\d+)ms dur (\d+)ms flip (\d+)ms sel \d+ms "
                   rb"dirty=(?:true|false) route=(\w+)\r?\n",re.M)


def home_progress(raw):
    """Measure the white fill on the translucent top Now Playing widget."""
    # HomeApp::rect and progress_fill: (21,69,438,180), 36px side insets,
    # 5px track beginning 20px above the bottom. Sample its solid centre.
    row = list(visible_pixels(raw, 231, 232))
    bar = row[57:423]
    filled = bar.count(0xffffff)
    # The wallpaper changes the unfilled rail. Its white overlay (alpha 70)
    # over tinted glass leaves each channel below white, above the dark glass.
    recognized = (bar[:filled] == [0xffffff] * filled
                  and all(70 <= (p >> shift & 255) <= 224
                          for p in bar[filled:] for shift in (0, 8, 16))
                  and row[56] != bar[0] and row[423] != bar[-1])
    # stress20 ends at x=300 on the player's [30,450] rail. Keep the
    # observed length independent from seek consistency and timing validity.
    target = (300-30)*len(bar)//420
    return dict(recognized=recognized,filled_px=filled if recognized else None,
                total_px=len(bar),consistent_with_seek=recognized and target-11<=filled<=target+33)


def motion_records(log, trace, scene, percentile):
    actions=[s.split() for s in trace.splitlines() if s.startswith("ACTION ")]
    downs=[int(n) for n in re.findall(r"^EVINJ down (\d+) ",trace,re.M)]
    ups=[int(n) for n in re.findall(r"^EVINJ up (\d+) ",trace,re.M)]
    bounds=[s.split() for s in trace.splitlines() if s.startswith("PROFILE_BYTES ")]
    if not actions or not len(actions)==len(downs)==len(ups)==len(bounds):
        raise ValueError("missing profile boundaries")
    lines=list(FRAME.finditer(log))
    if not lines or any(int(r[1])!=n for n,r in enumerate(lines)):
        raise ValueError("non-contiguous or malformed profile")
    wanted="seek" if scene=="transition" else scene
    route=b"NowPlaying" if wanted=="seek" else b"Library"
    windows=[]
    all_rows=[]
    prior=0
    for action,down,up,columns in zip(actions,downs,ups,bounds):
        stamp,start,stop,left,right=map(int,columns[1:])
        if stamp!=down or not down<=start<=stop<=up or not prior<=left<=right<=len(log):
            raise ValueError("profile clock or byte extent mismatch")
        prior=right
        if action[3]!=wanted: continue
        inside=[m for m in lines if m.start()>=left and m.end()<=right]
        # We could have interrupted an in-flight frame before its log write.
        # Count only records after that first complete line, never interpolate.
        selected=inside[1:]
        if not selected or any(r[5]!=route for r in selected):
            raise ValueError(f"motion {action[1]}: empty or wrong route")
        all_rows.extend(selected)
        windows.append(dict(action=int(action[1]),start_us=start,end_us=stop,
                            start_byte=left,end_byte=right,first=int(selected[0][1]),
                            last=int(selected[-1][1]),records=len(selected)))
    if not all_rows: raise ValueError("profile contains no movement")
    def measures(values):
        return dict(p50_ms=percentile(values,.50),p95_ms=percentile(values,.95),
                    p99_ms=percentile(values,.99),max_ms=max(values))
    return dict(records=len(all_rows),windows=windows,
                draw=measures([int(r[3]) for r in all_rows]),
                logged_flip=measures([int(r[4]) for r in all_rows]),
                draw_plus_flip=measures([int(r[3])+int(r[4]) for r in all_rows]))
