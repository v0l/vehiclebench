#include "iso14229.h"
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static UDSServer_t srv;
static UDSTpIsoTpSock_t tp;
static volatile bool done = false;

static const uint8_t vin[17] = "WVWZZZ1KZAW000001";
static const uint8_t serial[4] = {0xDE, 0xAD, 0xBE, 0xEF};
static uint8_t blob[300];

static const uint8_t dtcs[] = {
    0x01, 0x00, 0x00, 0x09,
    0x01, 0x71, 0x00, 0x2F,
    0xC0, 0x73, 0x00, 0x08,
};

static void on_signal(int signum) {
    (void)signum;
    done = true;
}

static int on_read_did(UDSServer_t *s, UDSRDBIArgs_t *r) {
    switch (r->dataId) {
    case 0xF190:
        return r->copy(s, vin, sizeof(vin));
    case 0xF18C:
        return r->copy(s, serial, sizeof(serial));
    case 0xF1A0:
        return r->copy(s, blob, sizeof(blob));
    case 0xF186: {
        uint8_t session = s->sessionType;
        return r->copy(s, &session, 1);
    }
    default:
        return UDS_NRC_RequestOutOfRange;
    }
}

static int on_read_dtc(UDSServer_t *s, UDSRDTCIArgs_t *r) {
    uint8_t head[] = {0xFF};
    switch (r->type) {
    case 0x01: {
        uint8_t body[] = {0xFF, 0x01, 0x00, (uint8_t)(sizeof(dtcs) / 4)};
        return r->copy(s, body, sizeof(body));
    }
    case 0x02:
    case 0x0A: {
        int ret = r->copy(s, head, 1);
        if (ret != UDS_PositiveResponse) {
            return ret;
        }
        return r->copy(s, dtcs, sizeof(dtcs));
    }
    default:
        return UDS_NRC_SubFunctionNotSupported;
    }
}

static int on_event(UDSServer_t *s, UDSEvent_t ev, void *arg) {
    switch (ev) {
    case UDS_EVT_DiagSessCtrl: {
        UDSDiagSessCtrlArgs_t *a = (UDSDiagSessCtrlArgs_t *)arg;
        if (a->type == 0x01 || a->type == 0x03) {
            return UDS_PositiveResponse;
        }
        return UDS_NRC_SubFunctionNotSupported;
    }
    case UDS_EVT_ReadDataByIdent:
        return on_read_did(s, (UDSRDBIArgs_t *)arg);
    case UDS_EVT_ReadDTCInformation:
        return on_read_dtc(s, (UDSRDTCIArgs_t *)arg);
    default:
        return UDS_NRC_ServiceNotSupported;
    }
}

int main(int argc, char **argv) {
    const char *ifname = argc > 1 ? argv[1] : "vcan0";
    unsigned s3_ms = argc > 2 ? (unsigned)atoi(argv[2]) : 5100;
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = on_signal;
    sigaction(SIGINT, &sa, NULL);
    sigaction(SIGTERM, &sa, NULL);

    for (size_t i = 0; i < sizeof(blob); i++) {
        blob[i] = (uint8_t)i;
    }
    if (UDSServerTpIsoTpSockInit(&tp, ifname, 0x7E0, 0x7E8, 0x7DF)) {
        fprintf(stderr, "UDSServerTpIsoTpSockInit failed\n");
        return 1;
    }
    if (UDSServerInit(&srv)) {
        fprintf(stderr, "UDSServerInit failed\n");
        return 1;
    }
    srv.tp = (UDSTp_t *)&tp;
    srv.fn = on_event;
    srv.s3_ms = s3_ms;
    printf("uds reference server ready on %s\n", ifname);
    fflush(stdout);
    while (!done) {
        UDSServerPoll(&srv);
        struct timespec ts = {0, 1000000};
        nanosleep(&ts, NULL);
    }
    return 0;
}
