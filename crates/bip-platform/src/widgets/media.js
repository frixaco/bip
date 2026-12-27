// Run only inside Apple's osascript. No Apple events or media key toggles.
function run(argv) {
  const framework = $.NSBundle.bundleWithPath('/System/Library/PrivateFrameworks/MediaRemote.framework')
  if (!framework.load) throw Error('MediaRemote unavailable')
  const request = $.NSClassFromString('MRNowPlayingRequest')
  if (request.isNil()) throw Error('Now Playing unavailable')
  const path = request.localNowPlayingPlayerPath
  if (path.isNil() || path.client.isNil()) return 'null'
  const client = path.client
  const text = value => value && !value.isNil() ? ObjC.unwrap(value) : ''
  const action = argv[0]
  if (action === 'open') {
    ObjC.import('AppKit')
    const id = text(client.parentApplicationBundleIdentifier) || text(client.bundleIdentifier)
    if (!id) return 'false'
    const app = $.NSRunningApplication.runningApplicationsWithBundleIdentifier(id).firstObject
    if (app.isNil() || app.bundleURL.isNil()) return 'false'
    return JSON.stringify(Boolean($.NSWorkspace.sharedWorkspace.openURL(app.bundleURL)))
  }
  const item = request.localNowPlayingItem
  if (item.isNil()) return 'null'
  if (action !== 'read') {
    const command = { play: 0, pause: 1, next: 4, previous: 5 }[action]
    if (typeof command !== 'number') return 'false'
    ObjC.bindFunction('MRMediaRemoteSendCommand', ['bool', ['int', 'id']])
    return JSON.stringify($.MRMediaRemoteSendCommand(command, $.NSDictionary.dictionary))
  }
  const info = item.nowPlayingInfo
  if (!info || info.isNil()) return 'null'
  const field = key => info.objectForKey('kMRMediaRemoteNowPlayingInfo' + key)
  const playing = request.localIsPlaying
  if (playing === undefined) throw Error('Playback state unavailable')
  const result = {
    title: text(field('Title')), artist: text(field('Artist')),
    playing: Boolean(playing), app: text(client.displayName) || text(client.bundleIdentifier)
  }
  try {
    let data = field('ArtworkData')
    if (!data || data.isNil()) data = cover(request.alloc.initWithPlayerPath(path))
    if (data && data.length > 0 && data.length <= 3 * 1024 * 1024) {
      const bytes = text(data.base64EncodedStringWithOptions(0))
      const mime = bytes.startsWith('iVBOR') ? 'image/png' :
        bytes.startsWith('/9j/') ? 'image/jpeg' : text(field('ArtworkMIMEType'))
      if (/^image\/(png|jpeg|webp|gif|heic|avif)$/.test(mime)) {
        result.artwork = 'data:' + mime + ';base64,' + bytes
      }
    }
  } catch (_) { /* Artwork is optional, including on older versions of MediaRemote. */ }
  return JSON.stringify(result)
}

function cover(request) {
  if (!request || request.isNil()) return null
  const selector = $.NSSelectorFromString('requestNowPlayingItemArtworkWithCompletion:')
  if (!request.respondsToSelector(selector)) return null
  let reply
  // JXA needs a native block for this private selector. NSPredicate boxes
  // the two-object callback; keep it alive while servicing the run loop.
  const block = ObjC.block(['void', ['id', 'id']], (art, error) => { reply = art })
  const holder = $.NSPredicate.predicateWithBlock(block)
  ObjC.bindFunction('objc_msgSend', ['void', ['id', 'selector', 'id']])
  $.objc_msgSend(request, selector, holder.valueForKey('block'))
  const end = Date.now() + 200
  while (reply === undefined && Date.now() < end) {
    $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(0.01))
  }
  if (!reply || reply.isNil()) return null
  return reply.respondsToSelector($.NSSelectorFromString('imageData')) ? reply.imageData : reply
}
