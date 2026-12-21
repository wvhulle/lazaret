use crate::scans::scan_engine_page::clamd_socket_ownership::ClamdSocketOwnership;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClamdSocketView {
    SocketInspecting,
    SocketInspected(ClamdSocketOwnership),
}
