import asyncio
import base64
import json
import os
import re
import sys
import time
import urllib.parse
import uuid

sys.path.insert(0, os.environ.get('TIEBA_MCP_ROOT', r'D:\deepseek js\tieba-mcp'))

import aiohttp
import aiotieba
from server import (
    tieba_forum,
    tieba_threads,
    tieba_posts,
    tieba_comments,
    tieba_search_in_forum,
    tieba_search_global,
    tieba_user,
    tieba_reply_me,
)

USER_AGENT = (
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) '
    'AppleWebKit/537.36 (KHTML, like Gecko) '
    'Chrome/124.0.0.0 Safari/537.36'
)

DEFAULT_HEADERS = {
    'User-Agent': USER_AGENT,
    'Referer': 'https://tieba.baidu.com/',
    'Accept': 'application/json, text/javascript, */*; q=0.01',
}


def _parse_jsonp(text: str) -> dict:
    raw = (text or '').strip()
    if not raw:
        return {}
    if raw.startswith('{'):
        return json.loads(raw)
    m = re.match(r'^[^(]*\((.*)\)\s*;?\s*$', raw, flags=re.S)
    if m:
        return json.loads(m.group(1))
    return {}


async def _get_self_user_info(bduss: str) -> dict:
    async with aiotieba.Client(bduss) as client:
        info = await client.get_self_info()
    user_id = int(getattr(info, 'user_id', 0) or 0)
    if user_id <= 0:
        return {'valid': False, 'user': None}
    return {
        'valid': True,
        'user': {
            'userId': user_id,
            'userName': str(getattr(info, 'user_name', '') or ''),
            'nickName': str(getattr(info, 'nick_name', '') or ''),
            'portrait': str(getattr(info, 'portrait', '') or ''),
        },
    }


async def qr_init() -> dict:
    gid = str(uuid.uuid4()).upper()
    tt = int(time.time() * 1000)
    url = (
        f'https://passport.baidu.com/v2/api/getqrcode'
        f'?lp=pc&qrloginfrom=pc&gid={gid}&apiver=v3&tt={tt}'
    )
    timeout = aiohttp.ClientTimeout(total=12)
    async with aiohttp.ClientSession(headers=DEFAULT_HEADERS, timeout=timeout) as session:
        async with session.get(url) as resp:
            text = await resp.text()
    data = _parse_jsonp(text)
    errno = int(data.get('errno', -1))
    imgurl = str(data.get('imgurl') or '').strip()
    sign = str(data.get('sign') or '').strip()
    if errno != 0 or not imgurl or not sign:
        return {
            'ok': False,
            'error': f'获取百度登录二维码失败 (errno={errno})',
            'errno': errno,
        }
    qr_url = imgurl if imgurl.startswith('http') else f'https://{imgurl}'
    if not qr_url.startswith('https://passport.baidu.com/'):
        return {'ok': False, 'error': '百度二维码地址不在允许的域名白名单内'}
    qr_data_url = ''
    try:
        async with aiohttp.ClientSession(headers=DEFAULT_HEADERS, timeout=timeout) as img_session:
            async with img_session.get(qr_url) as img_resp:
                if img_resp.status == 200:
                    raw_img = await img_resp.read()
                    if raw_img:
                        ctype = (img_resp.headers.get('Content-Type') or 'image/png').split(';')[0].strip()
                        qr_data_url = f'data:{ctype};base64,' + base64.b64encode(raw_img).decode('ascii')
    except Exception:
        qr_data_url = ''
    return {
        'ok': True,
        'gid': gid,
        'sign': sign,
        'qrUrl': qr_url,
        'qrDataUrl': qr_data_url,
    }


async def _exchange_qr_token_for_bduss(session: aiohttp.ClientSession, token_v: str) -> str:
    tt = int(time.time() * 1000)
    encoded_v = urllib.parse.quote(str(token_v or ''), safe='')
    url = (
        f'https://passport.baidu.com/v3/login/main/qrbdusslogin'
        f'?v={tt}&bduss={encoded_v}&u=https%3A%2F%2Ftieba.baidu.com%2F'
        f'&loginVersion=v4&qrcode=1&tpl=tb&apiver=v3&tt={tt}'
    )
    async with session.get(url) as resp:
        text = await resp.text()
        if 'BDUSS' in resp.cookies and resp.cookies['BDUSS'].value:
            return resp.cookies['BDUSS'].value
        for header_val in resp.headers.getall('Set-Cookie', []):
            m = re.search(r'BDUSS=([^;\s]+)', header_val)
            if m and m.group(1):
                return m.group(1)
    for cookie in session.cookie_jar:
        if cookie.key == 'BDUSS' and cookie.value:
            return cookie.value
    try:
        parsed = _parse_jsonp(text)
        bduss = (
            parsed.get('data', {}).get('session', {}).get('bduss')
            or parsed.get('session', {}).get('bduss')
            or ''
        )
        if bduss:
            return str(bduss).strip()
    except Exception:
        pass
    m_body = re.search(r'"bduss"\s*:\s*"([^"]+)"', text, flags=re.I)
    if m_body:
        return m_body.group(1).strip()
    return ''


async def qr_poll(sign: str = '', gid: str = '') -> dict:
    sign = str(sign or '').strip()
    if not sign:
        return {'ok': False, 'status': 'error', 'error': '缺少二维码 sign 参数'}
    tt = int(time.time() * 1000)
    cb = f'tangram_guid_{tt}'
    encoded_sign = urllib.parse.quote(sign, safe='')
    url = (
        f'https://passport.baidu.com/channel/unicast'
        f'?channel_id={encoded_sign}&tpl=tb&apiver=v3&tt={tt}&callback={cb}'
    )
    timeout = aiohttp.ClientTimeout(total=4)
    async with aiohttp.ClientSession(headers=DEFAULT_HEADERS, timeout=timeout) as session:
        try:
            async with session.get(url) as resp:
                text = await resp.text()
        except asyncio.TimeoutError:
            return {'ok': True, 'status': 'waiting'}

        data = _parse_jsonp(text)
        errno = int(data.get('errno', -1))
        if errno == 1:
            return {'ok': True, 'status': 'waiting'}
        if errno == 2:
            return {'ok': True, 'status': 'expired'}
        if errno != 0:
            return {'ok': True, 'status': 'waiting', 'errno': errno}

        channel_v_raw = data.get('channel_v')
        if isinstance(channel_v_raw, str):
            try:
                channel_v = json.loads(channel_v_raw)
            except Exception:
                channel_v = {}
        elif isinstance(channel_v_raw, dict):
            channel_v = channel_v_raw
        else:
            channel_v = {}

        st = int(channel_v.get('status', -1))
        if st == 1:
            return {'ok': True, 'status': 'scanned'}
        if st == 0 and channel_v.get('v'):
            bduss = await _exchange_qr_token_for_bduss(session, str(channel_v['v']))
            if not bduss:
                return {'ok': False, 'status': 'error', 'error': '扫码已确认，但未能换取到有效 BDUSS'}
            try:
                check = await _get_self_user_info(bduss)
            except Exception as e:
                return {'ok': False, 'status': 'error', 'error': _redact(str(e), bduss)}
            if not check['valid']:
                return {'ok': False, 'status': 'error', 'error': '换取到的 BDUSS 校验未通过'}
            return {
                'ok': True,
                'status': 'logged_in',
                'bduss': bduss,
                'user': check['user'],
            }
        return {'ok': True, 'status': 'waiting'}


def _redact(text: str, secret: str = '') -> str:
    s = str(text or '')
    if secret and len(secret) >= 8:
        s = s.replace(secret, '***')
    s = re.sub(r'(BDUSS\s*[=:]\s*)[^;\s,"\'&]+', r'\1***', s, flags=re.I)
    return s


async def verify_bduss(probe_forum: str = 'nba') -> dict:
    bduss = os.environ.get('TIEBA_BDUSS', '').strip()
    has_bduss = bool(bduss)
    valid = False
    user = None
    auth_error = ''

    if has_bduss:
        try:
            check = await _get_self_user_info(bduss)
            valid = bool(check['valid'])
            user = check['user']
            if not valid:
                auth_error = '凭据已过期或无效（get_self_info 未返回有效用户）'
        except Exception as e:
            auth_error = _redact(str(e), bduss)

    forum_probe = {'ok': False, 'fid': 0, 'fname': probe_forum, 'error': ''}
    try:
        async with aiotieba.Client() as anon_client:
            fid = int(await anon_client.get_fid(probe_forum) or 0)
        forum_probe = {
            'ok': fid > 0,
            'fid': fid,
            'fname': probe_forum,
            'error': '' if fid > 0 else '未获取到有效贴吧 fid',
        }
    except Exception as e:
        forum_probe['error'] = _redact(str(e), bduss)

    return {
        'ok': True,
        'hasBduss': has_bduss,
        'valid': valid,
        'user': user,
        'authError': auth_error,
        'forumProbe': forum_probe,
    }


F = {
    'forum': tieba_forum,
    'threads': tieba_threads,
    'posts': tieba_posts,
    'comments': tieba_comments,
    'search_in_forum': tieba_search_in_forum,
    'search_global': tieba_search_global,
    'user': tieba_user,
    'reply_me': tieba_reply_me,
    'qr_init': qr_init,
    'qr_poll': qr_poll,
    'verify_bduss': verify_bduss,
}


async def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            q = json.loads(line)
            tool = q['tool']
            f = F[tool]
            out = await f(**q.get('args', {}))
            print(json.dumps(out, ensure_ascii=True), flush=True)
        except Exception as e:
            print(
                json.dumps({'ok': False, 'error': _redact(str(e), os.environ.get('TIEBA_BDUSS', ''))}, ensure_ascii=True),
                flush=True,
            )


if __name__ == '__main__':
    asyncio.run(main())
