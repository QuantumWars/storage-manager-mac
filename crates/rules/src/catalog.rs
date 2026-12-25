//! The lists: what is never touched, and which caches may be deleted.
//! Every path is relative to the home. A part may start
//! and end with `*`, which stands for any text.

/// Never touched, and neither is a folder that contains one of them.
pub const PROTECTED: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".config",
    ".gitconfig",
    ".zshrc",
    ".zprofile",
    ".zsh_history",
    ".password-store",
    "Library/Accounts",
    "Library/Application Support/AddressBook",
    "Library/Application Support/CallHistoryDB",
    "Library/Application Support/MobileSync",
    "Library/Application Support/com.apple.*",
    "Library/Application Support/Storage Manager",
    "Library/Application Support/1Password*",
    "Library/Application Support/Bitwarden*",
    "Library/Caches/com.apple.*",
    "Library/Caches/GeoServices",
    "Library/Calendars",
    "Library/CloudStorage",
    "Library/Containers/*com.apple.*",
    "Library/Containers/*1password*",
    "Library/Containers/*bitwarden*",
    "Library/Cookies",
    "Library/Daemon Containers",
    "Library/Fonts",
    "Library/Group Containers/*com.apple.*",
    "Library/Group Containers/*1password*",
    "Library/Group Containers/*bitwarden*",
    "Library/HomeKit",
    "Library/IdentityServices",
    "Library/Keychains",
    "Library/LaunchAgents",
    "Library/Mail",
    "Library/Messages",
    "Library/Mobile Documents",
    "Library/Photos",
    "Library/Preferences",
    "Library/Safari",
    "Library/Shortcuts",
    "Library/Suggestions",
];

/// May be cleaned, but what is in there is told to nobody. Apps keep chats and
/// other private things here, and macOS closes these folders to other apps.
pub const PRIVATE: &[&str] = &["Library/Containers/*", "Library/Group Containers/*", ".Trash"];

/// Folders that hold a whole library of someone's work.
pub const PROTECTED_PACKAGES: &[&str] = &[
    ".photoslibrary",
    ".musiclibrary",
    ".tvlibrary",
    ".aplibrary",
    ".fcpbundle",
    ".logicx",
    ".keychain-db",
];

/// Their contents can go to the Trash, but not the folders themselves.
pub const TOP_FOLDERS: &[&str] = &[
    "Applications",
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Movies",
    "Music",
    "Pictures",
    "Public",
];

/// The only parts of the Library where a leftover can go to the Trash.
pub const TRASHABLE_LIBRARY: &[&str] = &[
    "Library/Application Support",
    "Library/Caches",
    "Library/Containers",
    "Library/Group Containers",
    "Library/HTTPStorages",
    "Library/Logs",
    "Library/Saved Application State",
    "Library/WebKit",
];

pub const BUILD_FOLDERS: &[&str] = &[
    "node_modules",
    ".next",
    ".nuxt",
    ".turbo",
    ".svelte-kit",
    ".parcel-cache",
    "target",
    ".venv",
    "venv",
    "Pods",
    ".build",
    ".gradle",
];

/// How much it costs to get a cache back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cost {
    /// It comes back by itself, with a slower start or build.
    Low,
    /// It means a long download, so it is never ticked for the person.
    High,
}

#[derive(Clone, Copy, Debug)]
pub struct Cache {
    pub title: &'static str,
    pub path: &'static str,
    /// Apps or programs that must not be running.
    pub owners: &'static [&'static str],
    pub cost: Cost,
    /// Offer each item in the folder by itself.
    pub each: bool,
    pub rebuild: &'static str,
    /// The owner's own command, which is used if it is installed.
    pub tool: &'static [&'static str],
}

const fn cache(
    title: &'static str,
    path: &'static str,
    owners: &'static [&'static str],
    rebuild: &'static str,
) -> Cache {
    Cache { title, path, owners, cost: Cost::Low, each: false, rebuild, tool: &[] }
}

const fn costly(
    title: &'static str,
    path: &'static str,
    each: bool,
    rebuild: &'static str,
) -> Cache {
    Cache { title, path, owners: &[], cost: Cost::High, each, rebuild, tool: &[] }
}

const fn by_tool(
    title: &'static str,
    path: &'static str,
    owners: &'static [&'static str],
    rebuild: &'static str,
    tool: &'static [&'static str],
) -> Cache {
    Cache { title, path, owners, cost: Cost::Low, each: false, rebuild, tool }
}

const DOWNLOADS: &str = "Downloaded again when a project needs it";
const APP: &str = "The app fills it again while you use it";
const BUILDS: &str = "The next build makes it again, and takes longer";

pub const CACHES: &[Cache] = &[
    // Creative apps
    cache(
        "After Effects disk cache",
        "Library/Caches/Adobe/After Effects",
        &["Adobe After Effects", "Adobe Media Encoder"],
        "Previews are rendered again when you play them",
    ),
    cache(
        "Adobe media cache files",
        "Library/Application Support/Adobe/Common/Media Cache Files",
        &["Adobe Premiere Pro", "Adobe After Effects", "Adobe Media Encoder", "Adobe Audition"],
        "Imported media is prepared again when a project opens",
    ),
    cache(
        "Adobe peak files",
        "Library/Application Support/Adobe/Common/Peak Files",
        &["Adobe Premiere Pro", "Adobe After Effects", "Adobe Media Encoder", "Adobe Audition"],
        "Audio waveforms are drawn again when a project opens",
    ),
    // Browsers and apps
    cache("Google Chrome cache", "Library/Caches/Google/Chrome", &["Google Chrome"], APP),
    cache("Brave cache", "Library/Caches/BraveSoftware", &["Brave Browser"], APP),
    cache("Firefox cache", "Library/Caches/Firefox", &["Firefox"], APP),
    cache("Microsoft Edge cache", "Library/Caches/Microsoft Edge", &["Microsoft Edge"], APP),
    cache("Spotify cache", "Library/Caches/com.spotify.client", &["Spotify"], APP),
    cache(
        "VS Code cached data",
        "Library/Application Support/Code/CachedData",
        &["Visual Studio Code"],
        APP,
    ),
    cache("VS Code cache", "Library/Application Support/Code/Cache", &["Visual Studio Code"], APP),
    cache(
        "VS Code downloaded extensions",
        "Library/Application Support/Code/CachedExtensionVSIXs",
        &["Visual Studio Code"],
        APP,
    ),
    cache("Slack cache", "Library/Application Support/Slack/Cache", &["Slack"], APP),
    cache("Discord cache", "Library/Application Support/discord/Cache", &["Discord"], APP),
    // JavaScript
    by_tool("npm cache", ".npm/_cacache", &[], DOWNLOADS, &["npm", "cache", "clean", "--force"]),
    cache("npx downloads", ".npm/_npx", &["npx"], DOWNLOADS),
    by_tool("pnpm store", "Library/pnpm/store", &[], DOWNLOADS, &["pnpm", "store", "prune"]),
    cache("Yarn cache", "Library/Caches/Yarn", &[], DOWNLOADS),
    cache("Bun cache", ".bun/install/cache", &[], DOWNLOADS),
    cache("Electron downloads", "Library/Caches/electron", &[], DOWNLOADS),
    cache("electron-builder downloads", "Library/Caches/electron-builder", &[], DOWNLOADS),
    cache("node-gyp headers", "Library/Caches/node-gyp", &[], DOWNLOADS),
    cache("Playwright browsers", "Library/Caches/ms-playwright", &[], DOWNLOADS),
    cache("Puppeteer browsers", ".cache/puppeteer", &[], DOWNLOADS),
    // Python
    by_tool("uv cache", ".cache/uv", &["uv", "uvx"], DOWNLOADS, &["uv", "cache", "clean"]),
    cache("pip cache", "Library/Caches/pip", &[], DOWNLOADS),
    cache("pip cache (hidden folder)", ".cache/pip", &[], DOWNLOADS),
    // Rust, Swift, Java, Go
    cache("Cargo downloads", ".cargo/registry/cache", &["cargo"], DOWNLOADS),
    cache("Cargo sources", ".cargo/registry/src", &["cargo", "rust-analyzer"], DOWNLOADS),
    cache("Swift package cache", "Library/Caches/org.swift.swiftpm", &["Xcode"], DOWNLOADS),
    cache("Gradle caches", ".gradle/caches", &["java"], DOWNLOADS),
    cache("Go build cache", "Library/Caches/go-build", &["go"], BUILDS),
    // Apple development
    cache("Xcode DerivedData", "Library/Developer/Xcode/DerivedData", &["Xcode"], BUILDS),
    cache(
        "Xcode device support",
        "Library/Developer/Xcode/iOS DeviceSupport",
        &["Xcode"],
        "Copied again when you connect a device",
    ),
    cache(
        "Simulator caches",
        "Library/Developer/CoreSimulator/Caches",
        &["Simulator", "Xcode"],
        "Made again when a simulator starts",
    ),
    cache("CocoaPods cache", "Library/Caches/CocoaPods", &[], DOWNLOADS),
    by_tool(
        "Homebrew downloads",
        "Library/Caches/Homebrew",
        &["brew"],
        DOWNLOADS,
        &["brew", "cleanup", "--prune=all", "-s"],
    ),
    // AI models
    // Hugging Face models share one store of blobs, so they only go together.
    costly("Hugging Face models", ".cache/huggingface/hub", false, "A long download, often of several GB"),
    costly("Whisper", ".cache/whisper", true, "A long download"),
    costly("PyTorch", ".cache/torch/hub/checkpoints", true, "A long download"),
    // Logs
    cache("App logs", "Library/Logs", &[], "New logs are written as apps run"),
];
