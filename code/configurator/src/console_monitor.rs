use std::{error::Error, time::Duration};

use crate::drone_connection::{
    DroneConnection, LogFetchResult, SerialMspConnection, serial_connection::SerialConnection,
};

pub async fn console_monitor(port: &str) -> Result<(), Box<dyn Error>> {
    let connection = SerialConnection::connect_to_port(port).await?;
    let mut msp_connection = SerialMspConnection::new(connection);

    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let logs = msp_connection.query_log().await?;

        match logs {
            LogFetchResult::Logs(logs) => {
                for log in logs {
                    print!("{}", log.as_str())
                }
            }
            LogFetchResult::LoggingDisabled => {
                println!("Connection successful but controller was built with logging disabled");
            }
        }
    }
}
