//! A read-only look at a PCGenesis SQL Server.
//!
//! What this module does: signs in as the current Windows user, asks the server who it thinks we
//! are, lists table and column NAMES (no rows) for the finance schemas, and reads two small things
//! whose columns GaDOE's release scripts spell out: the bank list and the district control record.
//!
//! What keeps it read-only: PCGenesis's own setup gives every Windows user write access to the
//! database, so the server will not stop a write. This module is the guard. Every statement it can
//! send is a constant in [`sql`], none is built from input, none calls a stored procedure, and a
//! test checks each one is a single `SELECT`.

use serde::{Deserialize, Serialize};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tiberius::{AuthMethod, Client, Config, EncryptionLevel, Row};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

pub const DEFAULT_INSTANCE: &str = "SQLEXPRESSPCG";
pub const DEFAULT_DATABASE: &str = "PCGenesisDB";

/// Every statement Genie can send. Nothing else reaches the server.
pub mod sql {
    /// Session settings only: give up rather than wait on PCGenesis's locks, lose any deadlock,
    /// and take no shared locks, so a check can never hold up someone working in PCGenesis.
    pub const SESSION: &str = "SET LOCK_TIMEOUT 3000; SET DEADLOCK_PRIORITY LOW; SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;";

    pub const WHO_AM_I: &str = "SELECT CAST(SUSER_SNAME() AS nvarchar(256)), CAST(@@SERVERNAME AS nvarchar(256)), CAST(DB_NAME() AS nvarchar(256)), CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(128)), CAST(SERVERPROPERTY('Edition') AS nvarchar(128))";

    pub const SCHEMA_COUNTS: &str = "SELECT CAST(TABLE_SCHEMA AS nvarchar(128)), CAST(TABLE_TYPE AS nvarchar(20)), CAST(COUNT(*) AS int) FROM INFORMATION_SCHEMA.TABLES GROUP BY TABLE_SCHEMA, TABLE_TYPE ORDER BY TABLE_SCHEMA, TABLE_TYPE";

    /// Table and column names for the finance and menu schemas. Payroll, personnel and CPI are
    /// deliberately left out.
    pub const COLUMNS: &str = "SELECT CAST(c.TABLE_SCHEMA AS nvarchar(128)), CAST(c.TABLE_NAME AS nvarchar(128)), CAST(t.TABLE_TYPE AS nvarchar(20)), CAST(c.COLUMN_NAME AS nvarchar(128)), CAST(c.DATA_TYPE AS nvarchar(128)), CAST(COALESCE(c.CHARACTER_MAXIMUM_LENGTH, 0) AS int), CAST(COALESCE(c.NUMERIC_PRECISION, 0) AS int), CAST(COALESCE(c.NUMERIC_SCALE, 0) AS int), CAST(c.IS_NULLABLE AS nvarchar(3)), CAST(c.ORDINAL_POSITION AS int) FROM INFORMATION_SCHEMA.COLUMNS c JOIN INFORMATION_SCHEMA.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME WHERE c.TABLE_SCHEMA IN ('FAR', 'MENU') ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION";

    /// Column NAMES of the user-profile tables, so permissions can be designed. No rows: that
    /// table holds password fields and Genie never selects from it.
    pub const MASTER_COLUMNS: &str = "SELECT CAST(c.TABLE_SCHEMA AS nvarchar(128)), CAST(c.TABLE_NAME AS nvarchar(128)), CAST(t.TABLE_TYPE AS nvarchar(20)), CAST(c.COLUMN_NAME AS nvarchar(128)), CAST(c.DATA_TYPE AS nvarchar(128)), CAST(COALESCE(c.CHARACTER_MAXIMUM_LENGTH, 0) AS int), CAST(COALESCE(c.NUMERIC_PRECISION, 0) AS int), CAST(COALESCE(c.NUMERIC_SCALE, 0) AS int), CAST(c.IS_NULLABLE AS nvarchar(3)), CAST(c.ORDINAL_POSITION AS int) FROM PCG_Master.INFORMATION_SCHEMA.COLUMNS c JOIN PCG_Master.INFORMATION_SCHEMA.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME WHERE c.TABLE_SCHEMA = 'UPA' ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION";

    /// Bank code, name and active flag. Account numbers and balances are not read.
    pub const BANKS: &str = "SELECT CAST(bank_file_code AS nvarchar(10)), CAST(BANK_FILE_name AS nvarchar(100)), CAST(BANK_FILE_isactive AS nvarchar(1)) FROM FAR.Bank_File ORDER BY bank_file_code";

    pub const DISTRICT: &str = "SELECT TOP 1 CAST(CTRL_DISTRICT_NO AS nvarchar(20)), CAST(CTRL_DISTRICT_NAME AS nvarchar(100)), CAST(CTRL_LAST_CLOSE_YR AS nvarchar(20)), CAST(CTRL_LAST_CLOSE_MO AS nvarchar(20)), CAST(CTRL_HIGHEST_TRANS_DATE AS nvarchar(30)) FROM FAR.Control_99_System";

    pub const QUERIES: [&str; 6] = [WHO_AM_I, SCHEMA_COUNTS, COLUMNS, MASTER_COLUMNS, BANKS, DISTRICT];

    pub const BANK_COLUMNS: [&str; 3] = ["bank_file_code", "BANK_FILE_name", "BANK_FILE_isactive"];
    pub const DISTRICT_COLUMNS: [&str; 5] = ["CTRL_DISTRICT_NO", "CTRL_DISTRICT_NAME", "CTRL_LAST_CLOSE_YR", "CTRL_LAST_CLOSE_MO", "CTRL_HIGHEST_TRANS_DATE"];
}

/// The finance tables Genie's screens are built on, as named in GaDOE's index script.
pub const NEEDED_TABLES: [(&str, &str); 21] = [
    ("Vendor", "vendors"),
    ("Account", "budget accounts"),
    ("AccountR", "revenue accounts"),
    ("AccountG", "balance sheet accounts"),
    ("Chart_Of_Accounts", "the link between account kinds"),
    ("Purchase_Order", "purchase orders"),
    ("Purchase_Order_Distribution", "purchase order lines"),
    ("Expense", "claims"),
    ("Expense_Distribution", "claim lines"),
    ("Vendor_Check_Control", "checks"),
    ("Journal_Entry", "journal entries"),
    ("Journal_Entry_Detail", "journal entry lines"),
    ("Bank_File", "banks"),
    ("Control_99_System", "district and closing dates"),
    ("Name_02_Fund", "fund names"),
    ("Name_04_Program", "program names"),
    ("Name_05_Function", "function names"),
    ("Name_06_Object", "object names"),
    ("Name_07_Fac_Bldg", "facility names"),
    ("Revenue_Source", "revenue source names"),
    ("Facility", "facilities"),
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Target {
    pub server: String,
    pub instance: String,
    pub database: String,
}

impl Target {
    /// Rejects anything that is not a plain host, instance or database name.
    pub fn validate(&self) -> Result<(), String> {
        let plain = |text: &str, extra: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
        if self.server.len() > 253 || !plain(&self.server, ".-_") {
            return Err("The server name can only have letters, numbers, dots and dashes.".into());
        }
        if !self.instance.is_empty() && (self.instance.len() > 16 || !plain(&self.instance, "_$#")) {
            return Err("The instance name can only have letters, numbers and underscores.".into());
        }
        if self.database.len() > 128 || !plain(&self.database, "_") {
            return Err("The database name can only have letters, numbers and underscores.".into());
        }
        Ok(())
    }

    pub fn display(&self) -> String {
        if self.instance.is_empty() { self.server.clone() } else { format!("{}\\{}", self.server, self.instance) }
    }
}

pub enum Auth {
    /// The signed-in Windows user, the same identity PCGenesis itself uses.
    Integrated,
    /// A SQL login, for automated tests against a throwaway server. Not compiled into the app.
    #[cfg(feature = "dev-sql-login")]
    SqlLogin { user: String, password: String },
}

#[derive(Clone, Debug, Serialize)]
pub struct Stage {
    pub key: &'static str,
    pub label: &'static str,
    /// "ok", "failed" or "skipped".
    pub state: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Identity {
    pub login: String,
    pub server: String,
    pub database: String,
    pub version: String,
    pub edition: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SchemaCount {
    pub schema: String,
    pub kind: String,
    pub count: i32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Column {
    pub schema: String,
    pub table: String,
    pub kind: String,
    pub name: String,
    pub data_type: String,
    pub length: i32,
    pub precision: i32,
    pub scale: i32,
    pub nullable: bool,
    pub position: i32,
}

impl Column {
    pub fn type_text(&self) -> String {
        match self.data_type.as_str() {
            "decimal" | "numeric" => format!("{}({},{})", self.data_type, self.precision, self.scale),
            "char" | "varchar" | "nchar" | "nvarchar" | "binary" | "varbinary" => {
                if self.length < 0 { format!("{}(max)", self.data_type) } else { format!("{}({})", self.data_type, self.length) }
            }
            other => other.to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct BankRow {
    pub code: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct District {
    pub number: String,
    pub name: String,
    pub last_closed_year: String,
    pub last_closed_month: String,
    pub highest_transaction_date: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Need {
    pub table: &'static str,
    pub purpose: &'static str,
    pub found: bool,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub target: Target,
    pub started_utc: String,
    pub connected: bool,
    /// Something on the server accepted a connection, even if sign-in then failed.
    pub reached: bool,
    /// The server answered and turned this Windows account away.
    pub refused: bool,
    /// The server said it accepts named pipes and not TCP.
    pub pipes_only: bool,
    /// How the working connection was made, when there is one.
    pub via: Option<String>,
    /// What the server's SQL Browser service said, word for word.
    pub browser_reply: Option<String>,
    pub stages: Vec<Stage>,
    pub identity: Option<Identity>,
    pub schema_counts: Vec<SchemaCount>,
    pub columns: Vec<Column>,
    pub master_columns: Vec<Column>,
    pub needs: Vec<Need>,
    pub banks: Vec<BankRow>,
    pub district: Option<District>,
}

impl Report {
    pub(crate) fn new(target: Target) -> Self {
        Report {
            target,
            started_utc: utc_now(),
            connected: false,
            reached: false,
            refused: false,
            pipes_only: false,
            via: None,
            browser_reply: None,
            stages: Vec::new(),
            identity: None,
            schema_counts: Vec::new(),
            columns: Vec::new(),
            master_columns: Vec::new(),
            needs: Vec::new(),
            banks: Vec::new(),
            district: None,
        }
    }

    pub(crate) fn stage(&mut self, key: &'static str, label: &'static str, state: &'static str, detail: impl Into<String>) {
        self.stages.push(Stage { key, label, state, detail: detail.into() });
    }

    /// The whole report as plain text, for saving and carrying back.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut line = |text: String| {
            out.push_str(&text);
            out.push_str("\r\n");
        };
        line("PCGenesis Genie connection report".into());
        line(format!("Made {} UTC", self.started_utc));
        line(format!("Server {}  database {}", self.target.display(), self.target.database));
        line(String::new());
        line("This file holds table and column NAMES, the bank names, the district name, your Windows sign-in name,".into());
        line("and the server's own description of how it accepts connections (its name, version and pipe name).".into());
        line("It holds no vendors, accounts, amounts, employees or payroll. Nothing was changed on the server.".into());
        line(String::new());
        line("STEPS".into());
        for stage in &self.stages {
            line(format!("  [{}] {}: {}", stage.state, stage.label, stage.detail));
        }
        if let Some(reply) = &self.browser_reply {
            line(String::new());
            line("WHAT THE SERVER SAID ABOUT HOW TO CONNECT".into());
            line(format!("  {reply}"));
        }
        if let Some(who) = &self.identity {
            line(String::new());
            line("SIGNED IN".into());
            line(format!("  login     {}", who.login));
            line(format!("  server    {}", who.server));
            line(format!("  database  {}", who.database));
            line(format!("  version   {} ({})", who.version, who.edition));
        }
        if let Some(district) = &self.district {
            line(String::new());
            line("DISTRICT".into());
            line(format!("  {} {}", district.number, district.name));
            line(format!("  last closed year {} month {}", district.last_closed_year, district.last_closed_month));
            line(format!("  highest transaction date {}", district.highest_transaction_date));
        }
        if !self.banks.is_empty() {
            line(String::new());
            line("BANKS".into());
            for bank in &self.banks {
                line(format!("  {}  {}{}", bank.code, bank.name, if bank.active { "" } else { "  (inactive)" }));
            }
        }
        if !self.needs.is_empty() {
            line(String::new());
            line("TABLES GENIE NEEDS".into());
            for need in &self.needs {
                line(format!("  [{}] FAR.{} ({}), {} columns", if need.found { "found" } else { "MISSING" }, need.table, need.purpose, need.columns.len()));
            }
        }
        if !self.schema_counts.is_empty() {
            line(String::new());
            line("SCHEMAS (counts only)".into());
            for count in &self.schema_counts {
                line(format!("  {}  {}  {}", count.schema, count.kind, count.count));
            }
        }
        for (title, columns) in [("COLUMNS", &self.columns), ("USER PROFILE COLUMNS (names only, no rows read)", &self.master_columns)] {
            if columns.is_empty() {
                continue;
            }
            line(String::new());
            line(title.into());
            let mut current = String::new();
            for column in columns {
                let table = format!("{}.{}", column.schema, column.table);
                if table != current {
                    line(format!("{table}  [{}]", column.kind));
                    current = table;
                }
                line(format!("    {}  {}{}", column.name, column.type_text(), if column.nullable { "  null" } else { "" }));
            }
        }
        out
    }
}

/// Runs the whole check. Blocks until it finishes or times out (about a minute at worst).
pub fn check(target: Target, auth: Auth) -> Report {
    if let Err(message) = target.validate() {
        let mut report = Report::new(target);
        report.stage("browser", "Ask the server how to connect", "failed", message);
        return report;
    }
    let fallback = target.clone();
    // A thread of its own, so this also works when called from inside another async runtime.
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let report = runtime.block_on(run(target, auth));
        // Do not wait for a pipe that is still being opened after its time limit.
        runtime.shutdown_background();
        report
    })
    .join()
    .unwrap_or_else(|_| {
        let mut report = Report::new(fallback);
        report.stage("browser", "Ask the server how to connect", "failed", "The check stopped unexpectedly.");
        report
    })
}

pub(crate) type Connection = Client<Compat<Link>>;

/// How Genie talks to the server. SQL Server speaks the same protocol over either; many PCGenesis
/// servers have TCP/IP turned off and accept named pipes only.
pub enum Link {
    Tcp(TcpStream),
    #[cfg(windows)]
    Pipe(tokio::net::windows::named_pipe::NamedPipeClient),
}

impl tokio::io::AsyncRead for Link {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Link::Tcp(stream) => Pin::new(stream).poll_read(cx, buf),
            #[cfg(windows)]
            Link::Pipe(pipe) => Pin::new(pipe).poll_read(cx, buf),
        }
    }
}

impl tokio::io::AsyncWrite for Link {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Link::Tcp(stream) => Pin::new(stream).poll_write(cx, buf),
            #[cfg(windows)]
            Link::Pipe(pipe) => Pin::new(pipe).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Link::Tcp(stream) => Pin::new(stream).poll_flush(cx),
            #[cfg(windows)]
            Link::Pipe(pipe) => Pin::new(pipe).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Link::Tcp(stream) => Pin::new(stream).poll_shutdown(cx),
            #[cfg(windows)]
            Link::Pipe(pipe) => Pin::new(pipe).poll_shutdown(cx),
        }
    }
}

/// What the server's SQL Browser service says about one instance.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BrowserAnswer {
    /// The reply exactly as the server sent it.
    pub raw: String,
    pub found: bool,
    pub tcp_port: Option<u16>,
    pub pipe: Option<String>,
}

/// Reads a SQL Browser reply such as
/// `ServerName;PCGSQL01;InstanceName;SQLEXPRESSPCG;IsClustered;No;Version;16.0.1000.6;np;\\PCGSQL01\pipe\MSSQL$SQLEXPRESSPCG\sql\query;;`.
pub fn parse_browser_reply(raw: &str, instance: &str) -> BrowserAnswer {
    let mut answer = BrowserAnswer { raw: raw.trim_end_matches('\0').to_string(), ..Default::default() };
    // One reply can describe several instances, each ending in ";;".
    for block in raw.split(";;") {
        let parts: Vec<&str> = block.split(';').collect();
        let value = |key: &str| parts.chunks(2).find(|pair| pair.len() == 2 && pair[0].eq_ignore_ascii_case(key)).map(|pair| pair[1].trim());
        if value("InstanceName").is_some_and(|name| name.eq_ignore_ascii_case(instance)) {
            answer.found = true;
            answer.tcp_port = value("tcp").and_then(|port| port.parse().ok());
            answer.pipe = value("np").filter(|path| path.starts_with(r"\\")).map(str::to_string);
        }
    }
    answer
}

/// Asks the SQL Browser service (UDP 1434) about one instance. `None` means nothing answered.
async fn ask_browser(address: (&str, u16), instance: &str) -> Option<BrowserAnswer> {
    let socket = tokio::net::UdpSocket::bind(("0.0.0.0", 0)).await.ok()?;
    // CLNT_UCAST_INST: 0x04 followed by the instance name.
    let mut request = vec![0x04u8];
    request.extend_from_slice(instance.as_bytes());
    let mut buffer = vec![0u8; 8192];
    // If the question about one instance goes unanswered, ask for the whole list (0x03).
    for request in [request.clone(), request, vec![0x03u8]] {
        if socket.send_to(&request, address).await.is_err() {
            return None;
        }
        if let Ok(Ok((length, _))) = timeout(Duration::from_secs(3), socket.recv_from(&mut buffer)).await {
            // SVR_RESP: 0x05, a two-byte length, then the text.
            if length > 3 && buffer[0] == 0x05 {
                return Some(parse_browser_reply(&String::from_utf8_lossy(&buffer[3..length]), instance));
            }
            return Some(BrowserAnswer { raw: format!("{} bytes that were not a SQL Browser reply", length), ..Default::default() });
        }
    }
    None
}

/// The pipe name SQL Server uses by default for an instance.
pub fn default_pipe(server: &str, instance: &str) -> String {
    if instance.is_empty() || instance.eq_ignore_ascii_case("MSSQLSERVER") {
        format!(r"\\{server}\pipe\sql\query")
    } else {
        format!(r"\\{server}\pipe\MSSQL${instance}\sql\query")
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Route {
    Tcp(u16),
    Pipe(String),
    /// A named pipe without SQL Server's own encryption. Last resort, and reported as such.
    PipePlain(String),
}

impl Route {
    fn key(&self) -> &'static str {
        match self {
            Route::Tcp(_) => "route_tcp",
            Route::Pipe(_) => "route_pipe",
            Route::PipePlain(_) => "route_pipe_plain",
        }
    }
    fn label(&self) -> &'static str {
        match self {
            Route::Tcp(_) => "Connect over TCP",
            Route::Pipe(_) => "Connect over a named pipe",
            Route::PipePlain(_) => "Connect over a named pipe, without SQL Server encryption",
        }
    }
    fn describe(&self, server: &str) -> String {
        match self {
            Route::Tcp(port) => format!("{server} port {port}"),
            Route::Pipe(path) | Route::PipePlain(path) => path.clone(),
        }
    }
}

/// The ways worth trying, in order, given what the browser said.
fn plan_routes(target: &Target, browser: Option<&BrowserAnswer>) -> Vec<Route> {
    let mut routes = Vec::new();
    let guessed = default_pipe(&target.server, &target.instance);
    match browser {
        Some(answer) if answer.found => {
            if let Some(port) = answer.tcp_port {
                routes.push(Route::Tcp(port));
            }
            if let Some(pipe) = &answer.pipe {
                routes.push(Route::Pipe(pipe.clone()));
                // The server names itself in the pipe path; also try the name we were given.
                if !pipe.eq_ignore_ascii_case(&guessed) {
                    routes.push(Route::Pipe(guessed.clone()));
                }
            }
        }
        _ => {
            if target.instance.is_empty() {
                routes.push(Route::Tcp(1433));
                routes.push(Route::Pipe(guessed.clone()));
            } else {
                routes.push(Route::Pipe(guessed.clone()));
                routes.push(Route::Tcp(1433));
            }
        }
    }
    let plain: Vec<Route> = routes.iter().filter_map(|r| if let Route::Pipe(path) = r { Some(Route::PipePlain(path.clone())) } else { None }).collect();
    routes.extend(plain);
    #[cfg(not(windows))]
    routes.retain(|r| matches!(r, Route::Tcp(_)));
    routes
}

async fn open_link(route: &Route, server: &str) -> Result<Link, String> {
    match route {
        Route::Tcp(port) => match timeout(Duration::from_secs(6), TcpStream::connect((server, *port))).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                Ok(Link::Tcp(stream))
            }
            Ok(Err(error)) => Err(format!("{server} port {port} did not accept a connection: {error}")),
            Err(_) => Err(format!("No answer from {server} on port {port} (6 seconds).")),
        },
        #[cfg(windows)]
        Route::Pipe(path) | Route::PipePlain(path) => {
            use tokio::net::windows::named_pipe::ClientOptions;
            const PIPE_BUSY: i32 = 231;
            for _ in 0..10 {
                // Opening a pipe on another computer can take a while, so it runs off to the side
                // with a limit.
                let name = path.clone();
                let opened = timeout(Duration::from_secs(15), tokio::task::spawn_blocking(move || ClientOptions::new().open(&name))).await;
                match opened {
                    Ok(Ok(Ok(pipe))) => return Ok(Link::Pipe(pipe)),
                    Ok(Ok(Err(error))) if error.raw_os_error() == Some(PIPE_BUSY) => tokio::time::sleep(Duration::from_millis(200)).await,
                    Ok(Ok(Err(error))) => return Err(format!("Could not open {path}: {}", explain_pipe(&error))),
                    Ok(Err(_)) => return Err(format!("Could not open {path}.")),
                    Err(_) => return Err(format!("No answer when opening {path} (15 seconds).")),
                }
            }
            Err(format!("{path} stayed busy."))
        }
        #[cfg(not(windows))]
        Route::Pipe(path) | Route::PipePlain(path) => Err(format!("Named pipes ({path}) only work on Windows.")),
    }
}

/// Finds a way in and signs in. Every step is written to the report.
pub(crate) async fn open(target: &Target, auth: Auth, report: &mut Report) -> Option<Connection> {

    let mut config = Config::new();
    config.host(&target.server);
    config.database(&target.database);
    config.application_name("PCGenesis Genie (read-only check)");
    config.readonly(true);
    // SQL Server Express uses a certificate it issued to itself, so the name cannot be verified.
    // The connection is still encrypted.
    config.trust_cert();
    config.authentication(match auth {
        Auth::Integrated => AuthMethod::Integrated,
        #[cfg(feature = "dev-sql-login")]
        Auth::SqlLogin { user, password } => AuthMethod::sql_server(user, password),
    });

    // 1. Ask the server how it wants to be reached.
    let mut browser = None;
    if !target.instance.is_empty() {
        browser = ask_browser((target.server.as_str(), 1434), &target.instance).await;
        match &browser {
            Some(answer) if answer.found => {
                let how = match (answer.tcp_port, &answer.pipe) {
                    (Some(port), Some(_)) => format!("TCP port {port} and named pipes"),
                    (Some(port), None) => format!("TCP port {port}"),
                    (None, Some(_)) => "named pipes only (TCP/IP is turned off on the server)".to_string(),
                    (None, None) => "no connection method Genie knows".to_string(),
                };
                report.stage("browser", "Ask the server how to connect", "ok", format!("{} is there and accepts {how}.", target.display()));
            }
            Some(_) => report.stage("browser", "Ask the server how to connect", "failed", format!("{} answered, but it has no database instance named {}.", target.server, target.instance)),
            None => report.stage("browser", "Ask the server how to connect", "failed", format!("No answer from the SQL Browser service on {} (UDP port 1434). Trying the usual ways anyway.", target.server)),
        }
        report.browser_reply = browser.as_ref().map(|answer| answer.raw.clone());
        report.pipes_only = browser.as_ref().is_some_and(|answer| answer.found && answer.tcp_port.is_none() && answer.pipe.is_some());
    }

    // 2. Try each way in turn until one signs in as the current Windows user.
    let mut routes = plan_routes(target, browser.as_ref());
    #[cfg(feature = "dev-sql-login")]
    if let Ok(pipe) = std::env::var("GENIE_DEV_PIPE") {
        routes = vec![Route::Pipe(pipe.clone()), Route::PipePlain(pipe)];
    }
    #[cfg(feature = "dev-sql-login")]
    let plain_only = std::env::var("GENIE_DEV_PIPE_PLAIN").is_ok();
    #[cfg(not(feature = "dev-sql-login"))]
    let plain_only = false;
    // Opening a pipe on a machine that is not there can hang for a long time, so when nothing
    // has answered yet, check that file sharing (which carries pipes) is reachable first.
    let server_seen = browser.is_some();
    let mut sharing_checked: Option<bool> = if server_seen { Some(true) } else { None };
    let mut client = None;
    let mut tried_encrypted_pipe_failed = plain_only;
    for route in routes.drain(..) {
        let is_pipe = !matches!(route, Route::Tcp(_));
        if matches!(route, Route::PipePlain(_)) && !tried_encrypted_pipe_failed {
            continue;
        }
        if plain_only && matches!(route, Route::Pipe(_)) {
            continue;
        }
        if is_pipe && route.describe(&target.server).starts_with(&format!(r"\\{}\", target.server)) {
            if sharing_checked.is_none() {
                sharing_checked = Some(matches!(timeout(Duration::from_secs(4), TcpStream::connect((target.server.as_str(), 445))).await, Ok(Ok(_))));
            }
            if sharing_checked == Some(false) {
                report.stage(route.key(), route.label(), "failed", format!("{} does not answer for file sharing (port 445), which named pipes travel over.", target.server));
                continue;
            }
        }
        let link = match open_link(&route, &target.server).await {
            Ok(link) => link,
            Err(error) => {
                report.stage(route.key(), route.label(), "failed", error);
                continue;
            }
        };
        report.reached = true;
        let mut attempt = config.clone();
        if let Route::Tcp(port) = route {
            attempt.port(port);
        }
        if matches!(route, Route::PipePlain(_)) {
            attempt.encryption(EncryptionLevel::NotSupported);
        }
        match timeout(Duration::from_secs(25), Client::connect(attempt, link.compat_write())).await {
            Ok(Ok(connected)) => {
                let note = if matches!(route, Route::PipePlain(_)) { " SQL Server's own encryption was NOT used on this connection." } else { "" };
                report.stage(route.key(), route.label(), "ok", format!("Opened {}.{note}", route.describe(&target.server)));
                report.stage("sign_in", "Sign in with your Windows account", "ok", format!("Signed in and opened {}.", target.database));
                report.via = Some(match &route {
                    Route::Tcp(port) => format!("TCP port {port}"),
                    Route::Pipe(_) => "a named pipe".to_string(),
                    Route::PipePlain(_) => "a named pipe, without SQL Server encryption".to_string(),
                });
                client = Some(connected);
                break;
            }
            Ok(Err(error)) => {
                let text = error.to_string();
                report.stage(route.key(), route.label(), "failed", format!("Opened {}, but sign-in did not finish. {}", route.describe(&target.server), explain_sign_in(&text)));
                if is_refusal(&text) {
                    // The server gave a real answer. Asking again another way would only add
                    // failed sign-ins to its log.
                    report.refused = true;
                    break;
                }
                if matches!(route, Route::Pipe(_)) {
                    tried_encrypted_pipe_failed = true;
                }
            }
            Err(_) => {
                if matches!(route, Route::Pipe(_)) {
                    tried_encrypted_pipe_failed = true;
                }
                report.stage(route.key(), route.label(), "failed", format!("Opened {}, but the server stopped answering during sign-in (25 seconds).", route.describe(&target.server)));
            }
        }
    }
    let Some(mut client) = client else {
        report.stage("sign_in", "Sign in with your Windows account", if report.reached { "failed" } else { "skipped" }, if report.refused { "The server turned this Windows account away. See the step above." } else if report.reached { "None of the ways above got as far as a signed-in connection." } else { "Not tried, because nothing answered." });
        skip_rest(report, "identify");
        return None;
    };
    report.connected = true;

    if let Err(error) = session(&mut client).await {
        report.stage("identify", "Ask the server who you are", "failed", format!("Could not set the session to read-only-friendly settings: {error}"));
        skip_rest(report, "schema");
        return None;
    }
    Some(client)
}

/// Reads who we are, the table layout, the district record and the bank list.
pub(crate) async fn survey(client: &mut Connection, report: &mut Report) {
    // 3. Who does the server think we are?
    match rows(client, sql::WHO_AM_I).await {
        Ok(found) if !found.is_empty() => {
            let row = &found[0];
            let who = Identity { login: text(row, 0), server: text(row, 1), database: text(row, 2), version: text(row, 3), edition: text(row, 4) };
            report.stage("identify", "Ask the server who you are", "ok", format!("You are {} on {}.", who.login, who.server));
            report.identity = Some(who);
        }
        Ok(_) => report.stage("identify", "Ask the server who you are", "failed", "The server returned nothing."),
        Err(error) => report.stage("identify", "Ask the server who you are", "failed", error),
    }

    // 4. Table and column names.
    if let Ok(found) = rows(client, sql::SCHEMA_COUNTS).await {
        report.schema_counts = found.iter().map(|row| SchemaCount { schema: text(row, 0), kind: text(row, 1), count: number(row, 2) }).collect();
    }
    match rows(client, sql::COLUMNS).await {
        Ok(found) => {
            report.columns = found.iter().map(column).collect();
            report.needs = needs(&report.columns);
            let tables = count_tables(&report.columns);
            let missing = report.needs.iter().filter(|n| !n.found).count();
            let detail = if tables == 0 {
                "No finance tables are visible to this account.".to_string()
            } else if missing == 0 {
                format!("Read the names of {} columns in {tables} finance tables. All {} tables Genie needs are there.", report.columns.len(), report.needs.len())
            } else {
                format!("Read the names of {} columns in {tables} finance tables. {missing} of the {} tables Genie needs were not found.", report.columns.len(), report.needs.len())
            };
            report.stage("schema", "Read the table layout", if tables == 0 { "failed" } else { "ok" }, detail);
        }
        Err(error) => report.stage("schema", "Read the table layout", "failed", error),
    }
    match rows(client, sql::MASTER_COLUMNS).await {
        Ok(found) => {
            report.master_columns = found.iter().map(column).collect();
            let detail = if report.master_columns.is_empty() {
                "No user-profile tables are visible to this account.".to_string()
            } else {
                format!("Read the column names of {} user-profile tables. No rows were read.", count_tables(&report.master_columns))
            };
            report.stage("profile_layout", "Read the user-profile layout", if report.master_columns.is_empty() { "failed" } else { "ok" }, detail);
        }
        Err(error) => report.stage("profile_layout", "Read the user-profile layout", "failed", error),
    }

    // 5. Two small real reads, each only if its columns are really there.
    if has_columns(&report.columns, "Control_99_System", &sql::DISTRICT_COLUMNS) {
        match rows(client, sql::DISTRICT).await {
            Ok(found) if !found.is_empty() => {
                let row = &found[0];
                let district = District {
                    number: text(row, 0),
                    name: text(row, 1),
                    last_closed_year: text(row, 2),
                    last_closed_month: text(row, 3),
                    highest_transaction_date: text(row, 4),
                };
                report.stage("district", "Read the district record", "ok", format!("{} {}.", district.number, district.name));
                report.district = Some(district);
            }
            Ok(_) => report.stage("district", "Read the district record", "failed", "The control table is empty."),
            Err(error) => report.stage("district", "Read the district record", "failed", error),
        }
    } else {
        report.stage("district", "Read the district record", "skipped", "The control table does not have the columns Genie expected, so it was not read.");
    }
    if has_columns(&report.columns, "Bank_File", &sql::BANK_COLUMNS) {
        match rows(client, sql::BANKS).await {
            Ok(found) => {
                report.banks = found.iter().map(|row| BankRow { code: text(row, 0), name: text(row, 1), active: !matches!(text(row, 2).to_ascii_uppercase().as_str(), "N" | "0") }).collect();
                report.stage("banks", "Read the bank list", "ok", format!("{} banks.", report.banks.len()));
            }
            Err(error) => report.stage("banks", "Read the bank list", "failed", error),
        }
    } else {
        report.stage("banks", "Read the bank list", "skipped", "The bank table does not have the columns Genie expected, so it was not read.");
    }
}

async fn run(target: Target, auth: Auth) -> Report {
    let mut report = Report::new(target.clone());
    if let Some(mut client) = open(&target, auth, &mut report).await {
        survey(&mut client, &mut report).await;
        let _ = client.close().await;
    }
    report
}

const ORDER: [(&str, &str); 6] = [
    ("sign_in", "Sign in with your Windows account"),
    ("identify", "Ask the server who you are"),
    ("schema", "Read the table layout"),
    ("profile_layout", "Read the user-profile layout"),
    ("district", "Read the district record"),
    ("banks", "Read the bank list"),
];

pub(crate) fn skip_rest(report: &mut Report, from: &str) {
    let start = ORDER.iter().position(|(key, _)| *key == from).unwrap_or(0);
    for (key, label) in &ORDER[start..] {
        report.stage(key, label, "skipped", "Not tried, because an earlier step failed.");
    }
}

#[cfg(windows)]
fn explain_pipe(error: &std::io::Error) -> String {
    let hint = match error.raw_os_error() {
        Some(2) => "The server has no pipe by that name, so named pipes may be turned off for this instance.",
        Some(5) => "The server would not let this Windows account open the pipe.",
        Some(53) | Some(51) | Some(67) => "That computer could not be found on the network.",
        Some(1326) => "The server did not accept this Windows account.",
        _ => "",
    };
    if hint.is_empty() { error.to_string() } else { format!("{hint} Windows said: {error}") }
}

fn is_refusal(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("login failed") || lower.contains("18456") || lower.contains("cannot open database") || lower.contains("4060")
}

fn explain_sign_in(error: &str) -> String {
    let lower = error.to_lowercase();
    let hint = if lower.contains("login failed") || lower.contains("18456") {
        "The server answered, but it does not accept this Windows account."
    } else if lower.contains("cannot open database") || lower.contains("4060") {
        "Your account signed in, but it cannot open that database."
    } else if lower.contains("certificate") || lower.contains("tls") || lower.contains("handshake") {
        "The server and this computer could not agree on encryption."
    } else {
        "The server did not accept the sign-in."
    };
    format!("{hint} The server said: {error}")
}

async fn session(client: &mut Connection) -> Result<(), String> {
    client.simple_query(sql::SESSION).await.map_err(|e| e.to_string())?.into_results().await.map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) async fn rows(client: &mut Connection, statement: &'static str) -> Result<Vec<Row>, String> {
    debug_assert!(sql::QUERIES.contains(&statement) || crate::load::sql::QUERIES.contains(&statement));
    client.simple_query(statement).await.map_err(|e| e.to_string())?.into_first_result().await.map_err(|e| e.to_string())
}

pub(crate) fn text(row: &Row, index: usize) -> String {
    row.try_get::<&str, _>(index).ok().flatten().unwrap_or("").trim().to_string()
}

pub(crate) fn number(row: &Row, index: usize) -> i32 {
    row.try_get::<i32, _>(index).ok().flatten().unwrap_or(0)
}

fn column(row: &Row) -> Column {
    Column {
        schema: text(row, 0),
        table: text(row, 1),
        kind: if text(row, 2).eq_ignore_ascii_case("VIEW") { "view".into() } else { "table".into() },
        name: text(row, 3),
        data_type: text(row, 4),
        length: number(row, 5),
        precision: number(row, 6),
        scale: number(row, 7),
        nullable: text(row, 8).eq_ignore_ascii_case("YES"),
        position: number(row, 9),
    }
}

fn count_tables(columns: &[Column]) -> usize {
    let mut names: Vec<(&str, &str)> = columns.iter().map(|c| (c.schema.as_str(), c.table.as_str())).collect();
    names.dedup();
    names.len()
}

fn table_columns<'a>(columns: &'a [Column], table: &str) -> Vec<&'a Column> {
    columns.iter().filter(|c| c.schema.eq_ignore_ascii_case("FAR") && c.table.eq_ignore_ascii_case(table)).collect()
}

pub(crate) fn has_columns(columns: &[Column], table: &str, wanted: &[&str]) -> bool {
    let found = table_columns(columns, table);
    wanted.iter().all(|name| found.iter().any(|c| c.name.eq_ignore_ascii_case(name)))
}

pub fn needs(columns: &[Column]) -> Vec<Need> {
    NEEDED_TABLES
        .iter()
        .map(|(table, purpose)| {
            let found = table_columns(columns, table);
            Need { table, purpose, found: !found.is_empty(), columns: found.iter().map(|c| format!("{} {}", c.name, c.type_text())).collect() }
        })
        .collect()
}

/// `2026-12-08 19:04`, from the system clock, without a date library.
pub fn utc_now() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", rest / 3_600, rest % 3_600 / 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(statement: &str) -> Vec<String> {
        statement.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$').filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect()
    }

    /// The check's statements and the loader's: everything Genie can send.
    fn every_statement() -> impl Iterator<Item = &'static str> {
        sql::QUERIES.into_iter().chain(crate::load::sql::QUERIES)
    }

    #[test]
    fn every_query_is_one_select_and_nothing_else() {
        const FORBIDDEN: [&str; 16] = [
            "INSERT", "UPDATE", "DELETE", "MERGE", "EXEC", "EXECUTE", "DROP", "ALTER", "CREATE", "TRUNCATE", "INTO", "GRANT", "DENY", "REVOKE", "BACKUP", "OPENROWSET",
        ];
        for statement in every_statement() {
            assert!(statement.starts_with("SELECT "), "{statement}");
            assert!(!statement.contains(';'), "more than one statement: {statement}");
            assert!(!statement.contains("--") && !statement.contains("/*"), "comment in: {statement}");
            let found = words(statement);
            assert_eq!(found.iter().filter(|w| *w == "SELECT").count(), 1, "{statement}");
            for word in FORBIDDEN {
                assert!(!found.iter().any(|w| w == word), "{word} in: {statement}");
            }
            assert!(!found.iter().any(|w| w.starts_with("USP_") || w.starts_with("SP_") || w.starts_with("XP_")), "procedure in: {statement}");
        }
    }

    #[test]
    fn no_query_selects_everything_or_touches_sensitive_columns() {
        for statement in every_statement() {
            // The only star allowed is COUNT(*), or the multiplication that turns dollars into cents.
            assert!(!statement.replace("COUNT(*)", "").replace(") * 100", "").contains('*'), "{statement}");
            let upper = statement.to_ascii_uppercase();
            for word in [
                "PASSWORD", "PASS_HISTORY", "ACCOUNT_NUMBER", "BANK_FILE_CASH", "BANK_FILE_INVESTED", "ROUTING", " PAY.", " PER.", " CPI.", " SAND.", "SSN", "_ACH_", "W9", "EMPNO", "E_VERIFY",
                "FED_LLC", "NAME_CONTROL", "RECIPIENT_",
            ] {
                assert!(!upper.contains(word), "{word} in: {statement}");
            }
        }
        // The user-profile table is only ever read through INFORMATION_SCHEMA.
        assert!(!every_statement().any(|s| s.contains("UPA_File") || s.contains("UPA.UPA") || s.contains("PCG_Master") && !s.contains("INFORMATION_SCHEMA")));
    }

    #[test]
    fn session_setup_only_sets_options() {
        for part in sql::SESSION.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            assert!(part.starts_with("SET "), "{part}");
        }
    }

    #[test]
    fn targets_are_plain_names() {
        let good = Target { server: "FINANCE-PC".into(), instance: "SQLEXPRESSPCG".into(), database: "PCGenesisDB".into() };
        assert!(good.validate().is_ok());
        assert_eq!(good.display(), "FINANCE-PC\\SQLEXPRESSPCG");
        for bad in ["a;b", "a b", "", "x'--"] {
            assert!(Target { server: bad.into(), ..good.clone() }.validate().is_err());
            assert!(Target { database: bad.into(), ..good.clone() }.validate().is_err());
        }
        assert!(Target { instance: "bad name".into(), ..good.clone() }.validate().is_err());
        assert!(Target { instance: String::new(), ..good }.validate().is_ok());
    }

    #[test]
    fn a_dead_address_reports_which_step_failed() {
        // 127.0.0.1 with nothing listening: quick refusal, no network needed.
        let report = check(Target { server: "127.0.0.1".into(), instance: String::new(), database: "PCGenesisDB".into() }, Auth::Integrated);
        if report.reached {
            return; // A SQL Server is listening on this machine; nothing to assert here.
        }
        assert_eq!(report.stages[0].key, "route_tcp");
        assert!(report.stages.iter().all(|s| s.state != "ok"));
        assert_eq!(report.stages.iter().filter(|s| s.state == "skipped").count(), 6);
        assert!(report.to_text().contains("[failed] Connect over TCP"));
        assert!(report.to_text().contains("[skipped] Sign in with your Windows account: Not tried, because nothing answered."));
    }

    /// The reply a real pipes-only PCGenesis server gave.
    const PIPES_ONLY_REPLY: &str = r"ServerName;PCGSQL01;InstanceName;SQLEXPRESSPCG;IsClustered;No;Version;16.0.1000.6;np;\\PCGSQL01\pipe\MSSQL$SQLEXPRESSPCG\sql\query;;";

    fn finance() -> Target {
        Target { server: "pcgserver".into(), instance: "SQLEXPRESSPCG".into(), database: "PCGenesisDB".into() }
    }

    #[test]
    fn a_pipes_only_server_is_read_as_pipes_only() {
        let answer = parse_browser_reply(PIPES_ONLY_REPLY, "sqlexpresspcg");
        assert!(answer.found);
        assert_eq!(answer.tcp_port, None);
        assert_eq!(answer.pipe.as_deref(), Some(r"\\PCGSQL01\pipe\MSSQL$SQLEXPRESSPCG\sql\query"));
        assert_eq!(answer.raw, PIPES_ONLY_REPLY);

        let routes = plan_routes(&finance(), Some(&answer));
        let server_named = r"\\PCGSQL01\pipe\MSSQL$SQLEXPRESSPCG\sql\query".to_string();
        let as_given = r"\\pcgserver\pipe\MSSQL$SQLEXPRESSPCG\sql\query".to_string();
        assert_eq!(
            routes,
            [Route::Pipe(server_named.clone()), Route::Pipe(as_given.clone()), Route::PipePlain(server_named), Route::PipePlain(as_given)],
            "no TCP attempt when the server says TCP is off"
        );
    }

    #[test]
    fn other_browser_replies_are_read_too() {
        let both = r"ServerName;S1;InstanceName;OTHER;IsClustered;No;Version;15.0.2000.5;tcp;1433;;ServerName;S1;InstanceName;SQLEXPRESSPCG;IsClustered;No;Version;16.0.1000.6;tcp;50123;np;\\S1\pipe\MSSQL$SQLEXPRESSPCG\sql\query;;";
        let answer = parse_browser_reply(both, "SQLEXPRESSPCG");
        assert_eq!(answer.tcp_port, Some(50123));
        assert!(answer.pipe.is_some());
        let routes = plan_routes(&Target { server: "S1".into(), ..finance() }, Some(&answer));
        assert_eq!(routes[0], Route::Tcp(50123));
        assert!(matches!(routes[1], Route::Pipe(_)));

        let missing = parse_browser_reply(both, "NOPE");
        assert!(!missing.found);

        // Nothing answered: guess the usual pipe first, then the standard port.
        let blind = plan_routes(&finance(), None);
        assert_eq!(blind[0], Route::Pipe(r"\\pcgserver\pipe\MSSQL$SQLEXPRESSPCG\sql\query".into()));
        assert_eq!(blind[1], Route::Tcp(1433));
        assert_eq!(default_pipe("box", ""), r"\\box\pipe\sql\query");
    }

    #[test]
    fn the_browser_question_gets_its_answer_over_the_network() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let answer = runtime.block_on(async {
            // A stand-in SQL Browser that ignores the first question, to exercise the retry.
            let server = tokio::net::UdpSocket::bind(("127.0.0.1", 0)).await.unwrap();
            let port = server.local_addr().unwrap().port();
            tokio::spawn(async move {
                let mut buffer = [0u8; 64];
                let _ = server.recv_from(&mut buffer).await.unwrap();
                let (length, from) = server.recv_from(&mut buffer).await.unwrap();
                assert_eq!(&buffer[..length], b"\x04SQLEXPRESSPCG");
                let mut reply = vec![0x05, PIPES_ONLY_REPLY.len() as u8, 0];
                reply.extend_from_slice(PIPES_ONLY_REPLY.as_bytes());
                server.send_to(&reply, from).await.unwrap();
            });
            ask_browser(("127.0.0.1", port), "SQLEXPRESSPCG").await
        });
        let answer = answer.expect("an answer");
        assert!(answer.found && answer.tcp_port.is_none() && answer.pipe.is_some());

        // Nothing listening: no answer, and no hang.
        let silent = runtime.block_on(async {
            let unused = tokio::net::UdpSocket::bind(("127.0.0.1", 0)).await.unwrap().local_addr().unwrap().port();
            ask_browser(("127.0.0.1", unused), "SQLEXPRESSPCG").await
        });
        assert!(silent.is_none() || !silent.unwrap().found);
    }

    #[test]
    fn a_refusal_is_told_apart_from_a_broken_connection() {
        assert!(is_refusal("Token error: 'Login failed for user 'X'.' executing on server S (code: 18456)"));
        assert!(is_refusal("Cannot open database \"PCGenesisDB\" requested by the login."));
        assert!(!is_refusal("An error occured during the attempt of performing I/O: unexpected end of file"));
    }


    #[test]
    fn needs_and_text_come_from_the_columns() {
        let col = |table: &str, name: &str, data_type: &str, length| Column {
            schema: "FAR".into(),
            table: table.into(),
            kind: "table".into(),
            name: name.into(),
            data_type: data_type.into(),
            length,
            precision: 19,
            scale: 2,
            nullable: false,
            position: 1,
        };
        let columns = vec![col("Vendor", "Vendor_ID", "int", 0), col("Bank_File", "bank_file_code", "varchar", 4), col("Bank_File", "BANK_FILE_CASH", "decimal", 0)];
        let found = needs(&columns);
        assert_eq!(found.iter().filter(|n| n.found).count(), 2);
        assert_eq!(found[0].columns, ["Vendor_ID int"]);
        assert!(!has_columns(&columns, "Bank_File", &sql::BANK_COLUMNS));
        assert_eq!(columns[1].type_text(), "varchar(4)");
        assert_eq!(columns[2].type_text(), "decimal(19,2)");
        assert_eq!(count_tables(&columns), 2);
    }

    #[test]
    fn the_clock_reads_like_a_date() {
        let now = utc_now();
        assert_eq!(now.len(), 16);
        assert!(now.starts_with("20"));
    }
}
