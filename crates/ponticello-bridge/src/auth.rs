use ponticello_proto::hex::sha256_hex;
use ponticello_proto::wire::ApiError;
use std::collections::HashMap;
use subtle::ConstantTimeEq;

pub fn check(params: &HashMap<String, String>, api_key_sha256: &str) -> Result<(), ApiError> {
    let fail = |code: i32, message: &str| ApiError {
        code,
        message: message.to_owned(),
    };
    let other_ways = ["u", "p", "t", "s"].iter().any(|k| params.contains_key(*k));
    match params.get("apiKey") {
        Some(_) if other_ways => Err(fail(43, "two ways to sign in at once")),
        Some(key) => {
            let given = sha256_hex(key.as_bytes());
            if bool::from(given.as_bytes().ct_eq(api_key_sha256.as_bytes())) {
                Ok(())
            } else {
                Err(fail(44, "wrong API key"))
            }
        }
        None if other_ways => Err(fail(42, "this way to sign in is not supported")),
        None => Err(fail(10, "parameter missing")),
    }
}
