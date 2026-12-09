use std::time::Duration;
use base64::{engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}, Engine};
use reqwest::{Client, Url};
use ring::{rand::SystemRandom, signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING}};
use serde_json::{json, Value};
use crate::microsoft::field;

pub const TOKEN: &str = "https://login.live.com/oauth20_token.srf";
pub const SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";

pub struct Device {
    key: EcdsaKeyPair,
    proof: Value,
    token: String,
}

impl Device {
    pub async fn new(http: &Client) -> Result<Self, String> {
        let rng = SystemRandom::new();
        let algorithm = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let document = EcdsaKeyPair::generate_pkcs8(algorithm, &rng).map_err(|_| "Cannot create device key.")?;
        let key = EcdsaKeyPair::from_pkcs8(algorithm, document.as_ref(), &rng).map_err(|_| "Invalid device key.")?;
        let point = key.public_key().as_ref();
        let proof = json!({"kty":"EC","use":"sig","crv":"P-256","alg":"ES256",
            "x":URL_SAFE_NO_PAD.encode(&point[1..33]),"y":URL_SAFE_NO_PAD.encode(&point[33..65])});
        let mut device = Self { key, proof, token: String::new() };
        let body = json!({"RelyingParty":"http://auth.xboxlive.com","TokenType":"JWT","Properties":{
            "DeviceType":"Win32","Version":"10.16.0","AuthMethod":"ProofOfPossession",
            "Id":format!("{{{}}}", uuid::Uuid::new_v4().to_string().to_uppercase()),"ProofKey":device.proof}});
        let (response, _) = device.post(http, "https://device.auth.xboxlive.com/device/authenticate", body).await?;
        device.token = field(&response,"Token")?.to_owned();
        Ok(device)
    }

    async fn post(&self, http: &Client, endpoint: &str, payload: Value) -> Result<(Value, reqwest::header::HeaderMap), String> {
        let url = Url::parse(endpoint).map_err(|_| "Invalid Xbox endpoint.")?;
        let body = serde_json::to_vec(&payload).map_err(|_| "Invalid Xbox request.")?;
        let timestamp = ((chrono::Utc::now().timestamp() + 11_644_473_600) as u64 * 10_000_000).to_be_bytes();
        let version = 1u32.to_be_bytes();
        let message = [version.as_slice(), &timestamp, b"POST", url.path().as_bytes(), b"", body.as_slice(), b""].join(&0u8);
        let signature = self.key.sign(&SystemRandom::new(), &message).map_err(|_| "Device signature failed.")?;
        let header = STANDARD.encode([version.as_slice(), &timestamp, signature.as_ref()].concat());
        let contract = url.path() != "/authorize";
        let mut request = http.post(url).timeout(Duration::from_secs(30))
            .header("Signature", header).header("Content-Type","application/json").header("Accept","application/json").body(body);
        if contract { request = request.header("x-xbl-contract-version","1"); }
        let response = request.send().await.map_err(|_| "Could not contact Xbox services.")?;
        let status = response.status();
        if !status.is_success() { return Err(format!("Xbox rejected {endpoint} (HTTP {status}).")); }
        let headers = response.headers().clone();
        Ok((response.json().await.map_err(|_| "Invalid Xbox response.")?,headers))
    }

    pub async fn begin(&self, http: &Client, app: &str, title: u32, redirect: &str, state: &str, challenge: &str) -> Result<(Url,String), String> {
        let (response, headers) = self.post(http,"https://sisu.xboxlive.com/authenticate",json!({
            "AppId":app,"TitleId":title.to_string(),"DeviceToken":self.token,"Sandbox":"RETAIL","TokenType":"code",
            "Offers":[SCOPE],"RedirectUri":redirect,"Query":{"state":state,"code_challenge":challenge,
            "code_challenge_method":"S256","prompt":"select_account"}})).await?;
        let url = Url::parse(field(&response,"MsaOauthRedirect")?).map_err(|_| "Invalid Microsoft sign-in page.")?;
        if url.scheme() != "https" || !matches!(url.host_str(),Some("login.live.com" | "login.microsoftonline.com")) {
            return Err("Unexpected Microsoft sign-in page.".into());
        }
        let session = headers.get("X-SessionId").and_then(|v|v.to_str().ok()).ok_or("Missing Xbox session ID.")?;
        Ok((url,session.to_owned()))
    }

    pub async fn minecraft(&self,http:&Client,app:&str,ms:&str,session:Option<&str>) -> Result<(String,i64),String> {
        let (auth,_) = self.post(http,"https://sisu.xboxlive.com/authorize",json!({
            "AccessToken":format!("t={ms}"),"AppId":app,"DeviceToken":self.token,"ProofKey":self.proof,
            "Sandbox":"RETAIL","SessionId":session,"SiteName":"user.auth.xboxlive.com",
            "RelyingParty":"http://xboxlive.com","UseModernGamertag":true})).await?;
        let (xsts,_) = self.post(http,"https://xsts.auth.xboxlive.com/xsts/authorize",json!({
            "RelyingParty":"rp://api.minecraftservices.com/","TokenType":"JWT","Properties":{"SandboxId":"RETAIL",
            "DeviceToken":self.token,"UserTokens":[field(&auth["UserToken"],"Token")?],"TitleToken":field(&auth["TitleToken"],"Token")?}})).await?;
        let hash = field(&xsts["DisplayClaims"]["xui"][0],"uhs")?;
        let result = crate::microsoft::exchange(http,"https://api.minecraftservices.com/launcher/login",
            json!({"platform":"PC_LAUNCHER","xtoken":format!("XBL3.0 x={hash};{}",field(&xsts,"Token")?)}),"Minecraft Services").await?;
        crate::microsoft::session_lifetime(&result)
    }
}
