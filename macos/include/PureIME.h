/* PureIME.h — 森宝输入法引擎 C 接口（与 ime-core/src/ffi.rs 一一对应，改一处同步另一处）
 *
 * 约定：
 * - PureImeHandle 为不透明句柄，pureime_create 创建、pureime_destroy 销毁。
 * - 临时拼音状态由引擎侧（句柄）持有：外壳把 `；` 键事件翻译成
 *   pureime_temp_begin / pureime_temp_end 调用；连敲两下出真分号的上屏动作由外壳完成。
 * - pureime_query 返回新分配的 JSON 字符串，用完必须 pureime_free_string 释放：
 *   {"total":N,"page":P,"page_size":S,
 *    "candidates":[{"text":"中","source":"wubi","exact":true}, ...]}
 *   total 为上限（2000）内的候选总数；page 从 0 起。
 * - 字符串均为 UTF-8、NUL 结尾；NULL 入参安全。
 * - 模式：0=五笔拼音混打，1=纯拼音。字形：0=简体，1=繁体。
 */
#ifndef PUREIME_H
#define PUREIME_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct PureImeHandle PureImeHandle;

/* 创建引擎。dict_path 必填；convert_dir 为简繁表目录（NULL 或加载失败则无转换功能）；
 * user_freq_path 为本地词频文件（NULL 则只在内存学习）。失败返回 NULL。 */
PureImeHandle *pureime_create(const char *dict_path, const char *convert_dir,
                              const char *user_freq_path);
void pureime_destroy(PureImeHandle *handle);

/* 分页查候选，返回 JSON（调用方释放）。出错返回 NULL。 */
char *pureime_query(PureImeHandle *handle, const char *input, uint32_t page,
                    uint32_t page_size);
void pureime_free_string(char *s);

/* 记录一次选词学习。返回 0 成功、-1 失败。 */
int32_t pureime_learn(PureImeHandle *handle, const char *input, const char *text);

void pureime_set_mode(PureImeHandle *handle, uint8_t mode);
uint8_t pureime_get_mode(PureImeHandle *handle);
void pureime_set_script(PureImeHandle *handle, uint8_t script);
uint8_t pureime_get_script(PureImeHandle *handle);

void pureime_temp_begin(PureImeHandle *handle);
void pureime_temp_end(PureImeHandle *handle);
uint8_t pureime_temp_active(PureImeHandle *handle);

/* 引擎版本号（静态字符串，不要释放）。 */
const char *pureime_version(void);

#ifdef __cplusplus
}
#endif

#endif /* PUREIME_H */
