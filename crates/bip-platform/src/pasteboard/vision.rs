use super::ImageText;
use crate::Mac;
use objc2::{
    available, msg_send,
    rc::{Allocated, Retained, autoreleasepool},
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString, NSURL};
use std::path::Path;

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {
    #[link_name = "OBJC_CLASS_$_VNRecognizeTextRequest"]
    static TEXT_REQUEST: AnyClass;
    #[link_name = "OBJC_CLASS_$_VNImageRequestHandler"]
    static IMAGE_HANDLER: AnyClass;
}

impl ImageText for Mac {
    fn recognize_text(&self, image: &Path) -> Result<String, String> {
        const FAILED: &str = "Could not read text from this image";
        autoreleasepool(|_| {
            let url = NSURL::from_file_path(image).ok_or(FAILED)?;
            let options = NSDictionary::<NSString, AnyObject>::new();
            // SAFETY: VNImageRequestHandler performs the single request synchronously.
            // Its results are VNRecognizedTextObservations; topCandidates: returns
            // VNRecognizedText objects. All objects stay on the calling worker.
            unsafe {
                let alloc: Allocated<AnyObject> = msg_send![&IMAGE_HANDLER, alloc];
                let handler: Option<Retained<AnyObject>> =
                    msg_send![alloc, initWithURL: &*url, options: &*options];
                let handler = handler.ok_or(FAILED)?;
                let request: Retained<AnyObject> = msg_send![&TEXT_REQUEST, new];
                if available!(macos = 13.0) {
                    let _: () = msg_send![&*request, setAutomaticallyDetectsLanguage: true];
                }
                let requests = NSArray::from_slice(&[&*request]);
                let result: Result<(), Retained<NSError>> =
                    msg_send![&*handler, performRequests: &*requests, error: _];
                result.map_err(|_| FAILED)?;
                let lines: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
                let mut text = Vec::new();
                for line in lines.ok_or(FAILED)?.to_vec() {
                    let candidates: Retained<NSArray<AnyObject>> =
                        msg_send![&*line, topCandidates: 1usize];
                    if let Some(best) = candidates.firstObject() {
                        let string: Retained<NSString> = msg_send![&*best, string];
                        text.push(string.to_string());
                    }
                }
                Ok(text.join("\n"))
            }
        })
    }
}
