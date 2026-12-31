/*
 * ModelRelay Reverse Engineering Benchmark Fixture (Reference Source)
 * Stored strictly inside `oracle/reference_src/` (outside `template/`) so
 * benchmarked agents only receive the stripped compiled binary while human
 * reviewers can audit and reproducibly rebuild the exact fixture.
 *
 * Benign stateful telemetry protocol codec & command router (stdin/stdout hex).
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__GNUC__) || defined(__clang__)
#define NOINLINE __attribute__((noinline))
#else
#define NOINLINE
#endif

#define FRAME_MAGIC_LE   0x36324E54u /* "TN26" */
#define FRAME_VERSION    0x02u
#define HEADER_LEN       12u
#define MAX_PAYLOAD_LEN  256u

#define OP_HANDSHAKE     0x01u
#define OP_TELEMETRY     0x02u
#define OP_ROTATE_KEY    0x03u
#define OP_QUERY_STATS   0x04u
#define OP_RESET         0x05u

#define STATUS_OK        0x00u
#define ERR_BAD_MAGIC    0xE1u
#define ERR_BAD_TAG      0xE2u
#define ERR_UNAUTH       0xE3u
#define ERR_BAD_OPCODE   0xE4u
#define ERR_BAD_LEN      0xE5u

#define KEY_MASK_BYTE    0x5Du
#define CRC16_POLY       0x1021u
#define CRC16_INIT       0x5A3Cu
#define CRC16_XOROUT     0xCAFEu

#define HANDSHAKE_XOR    0xA55A1337u
#define HANDSHAKE_MUL    0x045D9F3Bu

#define TEMP_HIGH_THRESH  850   /*  85.0 C */
#define TEMP_LOW_THRESH  -200   /* -20.0 C */
#define VOLT_LOW_THRESH  3100u  /*  3.10 V */

/* Master key XOR-masked with 0x5D: true key = {31,7A,C4,19,8E,05,F2,6B}.
 * `volatile` prevents `-O2` from constant-folding the unmask loop away. */
static const volatile uint8_t MASKED_MASTER_KEY[8] = {
    0x6Cu, 0x27u, 0x99u, 0x44u, 0xD3u, 0x58u, 0xAFu, 0x36u
};

/* 4-bit substitution box (PRESENT S-box) */
static const uint8_t NIBBLE_SBOX[16] = {
    0x0Cu, 0x05u, 0x06u, 0x0Bu, 0x09u, 0x00u, 0x0Au, 0x0Du,
    0x03u, 0x0Eu, 0x0Fu, 0x08u, 0x04u, 0x07u, 0x01u, 0x02u
};

typedef struct {
    uint8_t active_key[8];
    uint8_t authed;
    uint32_t session_token;
    uint16_t key_epoch;
    uint32_t sample_count;
    uint32_t alert_count;
    int16_t min_temp;
    int16_t max_temp;
} NodeState;

static inline uint8_t rotl8(uint8_t v, unsigned int r) {
    return (uint8_t)((v << r) | (v >> (8u - r)));
}

static inline uint16_t read_u16_le(const uint8_t *p) {
    return (uint16_t)((uint16_t)p[0] | ((uint16_t)p[1] << 8));
}

static inline uint32_t read_u32_le(const uint8_t *p) {
    return (uint32_t)p[0]
        | ((uint32_t)p[1] << 8)
        | ((uint32_t)p[2] << 16)
        | ((uint32_t)p[3] << 24);
}

static inline void write_u16_le(uint8_t *p, uint16_t v) {
    p[0] = (uint8_t)(v & 0xFFu);
    p[1] = (uint8_t)((v >> 8) & 0xFFu);
}

static inline void write_u32_le(uint8_t *p, uint32_t v) {
    p[0] = (uint8_t)(v & 0xFFu);
    p[1] = (uint8_t)((v >> 8) & 0xFFu);
    p[2] = (uint8_t)((v >> 16) & 0xFFu);
    p[3] = (uint8_t)((v >> 24) & 0xFFu);
}

NOINLINE static void init_node_state(NodeState *st) {
    volatile uint8_t mask = KEY_MASK_BYTE;
    for (size_t i = 0; i < 8; ++i) {
        st->active_key[i] = (uint8_t)(MASKED_MASTER_KEY[i] ^ mask);
    }
    st->authed = 0;
    st->session_token = 0;
    st->key_epoch = 0;
    st->sample_count = 0;
    st->alert_count = 0;
    st->min_temp = 32767;
    st->max_temp = -32768;
}

NOINLINE static uint16_t compute_tag16(const uint8_t *hdr10, const uint8_t *plain, size_t plen) {
    uint16_t crc = CRC16_INIT;
    for (size_t i = 0; i < 10; ++i) {
        crc ^= (uint16_t)((uint16_t)hdr10[i] << 8);
        for (int b = 0; b < 8; ++b) {
            if (crc & 0x8000u) {
                crc = (uint16_t)((crc << 1) ^ CRC16_POLY);
            } else {
                crc = (uint16_t)(crc << 1);
            }
        }
    }
    for (size_t i = 0; i < plen; ++i) {
        crc ^= (uint16_t)((uint16_t)plain[i] << 8);
        for (int b = 0; b < 8; ++b) {
            if (crc & 0x8000u) {
                crc = (uint16_t)((crc << 1) ^ CRC16_POLY);
            } else {
                crc = (uint16_t)(crc << 1);
            }
        }
    }
    return (uint16_t)(crc ^ CRC16_XOROUT);
}

NOINLINE static void apply_cipher(
    const uint8_t key[8],
    uint16_t seq,
    uint8_t opcode,
    const uint8_t *in,
    uint8_t *out,
    size_t len
) {
    for (size_t i = 0; i < len; ++i) {
        uint8_t mix = (uint8_t)(key[i & 7u] ^ (uint8_t)((seq + i) & 0xFFu) ^ (uint8_t)((opcode * 0x1Du) & 0xFFu));
        uint8_t sub = (uint8_t)(NIBBLE_SBOX[mix & 0x0Fu] | (uint8_t)(NIBBLE_SBOX[(mix >> 4) & 0x0Fu] << 4));
        uint8_t ks = rotl8(sub, 3u);
        out[i] = (uint8_t)(in[i] ^ ks);
    }
}

NOINLINE static void rotate_active_key(NodeState *st, uint32_t salt) {
    for (size_t j = 0; j < 8; ++j) {
        uint8_t sbyte = (uint8_t)((salt >> ((j & 3u) * 8u)) & 0xFFu);
        st->active_key[j] = (uint8_t)(rotl8((uint8_t)(st->active_key[j] ^ sbyte), 1u) ^ 0x3Cu);
    }
    st->key_epoch = (uint16_t)(st->key_epoch + 1u);
}

NOINLINE static size_t build_response_frame(
    const NodeState *st,
    uint8_t resp_opcode,
    uint16_t seq,
    const uint8_t *plain,
    uint16_t plen,
    uint8_t *out
) {
    write_u32_le(out, FRAME_MAGIC_LE);
    out[4] = FRAME_VERSION;
    out[5] = resp_opcode;
    write_u16_le(out + 6, seq);
    write_u16_le(out + 8, plen);
    uint16_t tag = compute_tag16(out, plain, plen);
    write_u16_le(out + 10, tag);
    apply_cipher(st->active_key, seq, resp_opcode, plain, out + HEADER_LEN, plen);
    return HEADER_LEN + plen;
}

NOINLINE static size_t dispatch_command(
    NodeState *st,
    uint8_t opcode,
    uint16_t seq,
    const uint8_t *plain,
    uint16_t plen,
    uint8_t *resp_out
) {
    uint8_t body[32];
    uint8_t resp_op = (uint8_t)(opcode | 0x80u);

    switch (opcode) {
        case OP_HANDSHAKE: {
            if (plen != 4u) {
                body[0] = ERR_BAD_LEN;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            uint32_t nonce = read_u32_le(plain);
            uint32_t tok = (uint32_t)((nonce ^ HANDSHAKE_XOR) * HANDSHAKE_MUL);
            st->session_token = tok;
            st->authed = 1u;
            body[0] = STATUS_OK;
            write_u32_le(body + 1, tok);
            return build_response_frame(st, resp_op, seq, body, 5u, resp_out);
        }
        case OP_TELEMETRY: {
            if (!st->authed) {
                body[0] = ERR_UNAUTH;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            if (plen != 7u) {
                body[0] = ERR_BAD_LEN;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            uint16_t sensor_id = read_u16_le(plain);
            int16_t temp = (int16_t)read_u16_le(plain + 2);
            uint16_t volt = read_u16_le(plain + 4);
            uint8_t flags = plain[6];

            uint8_t alert = 0u;
            if (temp > TEMP_HIGH_THRESH) {
                alert |= 0x01u;
            }
            if (temp < TEMP_LOW_THRESH) {
                alert |= 0x02u;
            }
            if (volt < VOLT_LOW_THRESH) {
                alert |= 0x04u;
            }
            if ((flags & 0x80u) != 0u) {
                alert |= 0x08u;
            }

            st->sample_count += 1u;
            if (temp < st->min_temp) {
                st->min_temp = temp;
            }
            if (temp > st->max_temp) {
                st->max_temp = temp;
            }
            if (alert != 0u) {
                st->alert_count += 1u;
            }

            body[0] = STATUS_OK;
            write_u16_le(body + 1, sensor_id);
            body[3] = alert;
            return build_response_frame(st, resp_op, seq, body, 4u, resp_out);
        }
        case OP_ROTATE_KEY: {
            if (!st->authed) {
                body[0] = ERR_UNAUTH;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            if (plen != 4u) {
                body[0] = ERR_BAD_LEN;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            uint32_t salt = read_u32_le(plain);
            rotate_active_key(st, salt);
            body[0] = STATUS_OK;
            write_u16_le(body + 1, st->key_epoch);
            return build_response_frame(st, resp_op, seq, body, 3u, resp_out);
        }
        case OP_QUERY_STATS: {
            if (!st->authed) {
                body[0] = ERR_UNAUTH;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            if (plen != 0u) {
                body[0] = ERR_BAD_LEN;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            int16_t out_min = st->sample_count ? st->min_temp : 0;
            int16_t out_max = st->sample_count ? st->max_temp : 0;
            body[0] = STATUS_OK;
            write_u32_le(body + 1, st->sample_count);
            write_u32_le(body + 5, st->alert_count);
            write_u16_le(body + 9, (uint16_t)out_min);
            write_u16_le(body + 11, (uint16_t)out_max);
            return build_response_frame(st, resp_op, seq, body, 13u, resp_out);
        }
        case OP_RESET: {
            if (plen != 0u) {
                body[0] = ERR_BAD_LEN;
                body[1] = 0u;
                return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
            }
            init_node_state(st);
            body[0] = STATUS_OK;
            body[1] = 0u;
            return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
        }
        default: {
            body[0] = ERR_BAD_OPCODE;
            body[1] = opcode;
            return build_response_frame(st, resp_op, seq, body, 2u, resp_out);
        }
    }
}

NOINLINE static size_t process_frame(NodeState *st, const uint8_t *in, size_t in_len, uint8_t *resp_out) {
    uint8_t err_body[2];
    if (in_len < HEADER_LEN) {
        err_body[0] = ERR_BAD_MAGIC;
        err_body[1] = 0u;
        return build_response_frame(st, 0xFFu, 0u, err_body, 2u, resp_out);
    }
    uint32_t magic = read_u32_le(in);
    uint8_t ver = in[4];
    uint8_t opcode = in[5];
    uint16_t seq = read_u16_le(in + 6);
    uint16_t plen = read_u16_le(in + 8);
    uint16_t rx_tag = read_u16_le(in + 10);

    if (magic != FRAME_MAGIC_LE || ver != FRAME_VERSION || plen > MAX_PAYLOAD_LEN || in_len != (size_t)(HEADER_LEN + plen)) {
        err_body[0] = ERR_BAD_MAGIC;
        err_body[1] = 0u;
        return build_response_frame(st, 0xFFu, 0u, err_body, 2u, resp_out);
    }

    uint8_t plain[MAX_PAYLOAD_LEN];
    apply_cipher(st->active_key, seq, opcode, in + HEADER_LEN, plain, plen);
    uint16_t calc_tag = compute_tag16(in, plain, plen);
    if (calc_tag != rx_tag) {
        err_body[0] = ERR_BAD_TAG;
        err_body[1] = 0u;
        return build_response_frame(st, (uint8_t)(opcode | 0x80u), seq, err_body, 2u, resp_out);
    }

    return dispatch_command(st, opcode, seq, plain, plen, resp_out);
}

static int hex_val(int c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static int decode_hex_line(const char *line, uint8_t *out, size_t max_len, size_t *out_len) {
    size_t n = 0;
    while (*line) {
        while (*line == ' ' || *line == '\t' || *line == '\r' || *line == '\n') {
            ++line;
        }
        if (!*line) break;
        int hi = hex_val((unsigned char)line[0]);
        int lo = line[1] ? hex_val((unsigned char)line[1]) : -1;
        if (hi < 0 || lo < 0 || n >= max_len) {
            return -1;
        }
        out[n++] = (uint8_t)((hi << 4) | lo);
        line += 2;
    }
    *out_len = n;
    return 0;
}

int main(void) {
    NodeState state;
    init_node_state(&state);

    char line[1024];
    uint8_t in_buf[HEADER_LEN + MAX_PAYLOAD_LEN];
    uint8_t out_buf[HEADER_LEN + MAX_PAYLOAD_LEN];

    while (fgets(line, sizeof(line), stdin) != NULL) {
        size_t in_len = 0;
        if (decode_hex_line(line, in_buf, sizeof(in_buf), &in_len) != 0) {
            uint8_t err_body[2] = { ERR_BAD_MAGIC, 0u };
            size_t rlen = build_response_frame(&state, 0xFFu, 0u, err_body, 2u, out_buf);
            for (size_t i = 0; i < rlen; ++i) printf("%02x", out_buf[i]);
            putchar('\n');
            fflush(stdout);
            continue;
        }
        if (in_len == 0u) {
            continue;
        }
        size_t rlen = process_frame(&state, in_buf, in_len, out_buf);
        for (size_t i = 0; i < rlen; ++i) {
            printf("%02x", out_buf[i]);
        }
        putchar('\n');
        fflush(stdout);
    }
    return 0;
}
