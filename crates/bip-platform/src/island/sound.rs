//! System sound cues for Dynamic Island activity transitions.

pub trait Agents {
    fn agent_sound(&self, waiting: bool);
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Agents;
    use crate::Mac;
    use block2::RcBlock;
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_foundation::{NSOperationQueue, NSString};

    impl Agents for Mac {
        fn agent_sound(&self, waiting: bool) {
            // SAFETY: NSSound's named instances are nullable. All AppKit access
            // happens on the main queue, with no thread data passed to the block.
            unsafe {
                NSOperationQueue::mainQueue().addOperationWithBlock(&RcBlock::new(move || {
                    let name = NSString::from_str(if waiting { "Glass" } else { "Pop" });
                    let sound: Option<Retained<AnyObject>> =
                        msg_send![class!(NSSound), soundNamed: &*name];
                    if let Some(sound) = sound {
                        let _: () = msg_send![&*sound, setVolume: 0.6f32];
                        let _: bool = msg_send![&*sound, play];
                    }
                }));
            }
        }
    }
}
