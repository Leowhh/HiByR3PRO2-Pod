// minimp3 的 C 壳：Rust 侧只经由这层非浮点 API 访问解码器。
// 本文件以 -mhard-float 编译（见 build.rs），走 SoC 自带 FPU；
// 二进制其余部分仍是 soft-float ABI，两边只在整数接口上交接。
#define MINIMP3_IMPLEMENTATION
#include "minimp3.h"

#include <stdlib.h>

void *r3mp3_new(void)
{
    mp3dec_t *dec = (mp3dec_t *)malloc(sizeof(mp3dec_t));
    if (dec)
        mp3dec_init(dec);
    return dec;
}

void r3mp3_reset(void *dec)
{
    mp3dec_init((mp3dec_t *)dec);
}

void r3mp3_free(void *dec)
{
    free(dec);
}

// 返回每声道样本数；used = 本次吃掉的字节数（含同步前跳过的垃圾数据）
int r3mp3_decode(void *dec, const unsigned char *buf, int len, short *pcm,
                 int *used, int *channels, int *hz)
{
    mp3dec_frame_info_t info;
    int n = mp3dec_decode_frame((mp3dec_t *)dec, buf, len, pcm, &info);
    *used = info.frame_bytes;
    *channels = info.channels;
    *hz = info.hz;
    return n;
}
