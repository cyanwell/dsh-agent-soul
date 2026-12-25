"""Single user gesture, one Windows media clock, no access to metadata or audio."""
import asyncio,datetime,math

def format_position(timeline,playing,rate,now):
    start=timeline.start_time.total_seconds()
    duration=timeline.end_time.total_seconds()-start
    seconds=timeline.position.total_seconds()-start
    if not 0<duration<=86400*15 or not 0<=seconds<=duration:return ""
    if playing:
        age=(now-timeline.last_updated_time).total_seconds()
        if not -3<=age<duration+60:return ""
        speed=1 if rate is None else float(rate)
        if not math.isfinite(speed) or not 0<=speed<=20:return ""
        seconds=min(duration,seconds+max(age,0)*speed)
    hours,rest=divmod(int(seconds),3600)
    return (f"{hours:02}:" if duration>=3600 else "")+f"{rest//60:02}:{rest%60:02}"

async def read_clock():
    from winrt.windows.media.control import (GlobalSystemMediaTransportControlsSessionManager as Manager,
                                              GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status)
    manager=await Manager.request_async()
    player=manager.get_current_session()
    if not player:return ""
    play=player.get_playback_info()
    if not play or play.playback_status not in (Status.PLAYING,Status.PAUSED):return ""
    return format_position(player.get_timeline_properties(),play.playback_status==Status.PLAYING,
                           play.playback_rate,datetime.datetime.now(datetime.timezone.utc))

def once():
    async def limited():return await asyncio.wait_for(read_clock(),2.5)
    try:return asyncio.run(limited())
    except Exception:return ""
