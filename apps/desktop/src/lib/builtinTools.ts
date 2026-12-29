// All tools registered by build_tools and files::build, including conditional ones.
// This describes the desktop release, not the tools offered in a particular turn.
export const BUILTIN_TOOLS = [
  { name: "current_time", label: "查看時間", description: "查詢主機所在地的日期、星期、時間與時區。" },
  { name: "play_action", label: "播放角色動作", description: "讓桌面角色播放一個支援的動作。" },
  { name: "remember", label: "記住資訊", description: "儲存一則資訊，供日後對話使用。" },
  { name: "recall", label: "搜尋記憶", description: "從已儲存的記憶與過去的對話中尋找相關內容。" },
  { name: "forget", label: "刪除記憶", description: "經你同意後刪除指定記憶，保留原本的對話。" },
  { name: "web_search", label: "搜尋網路", description: "搜尋相關網頁，列出連結與摘要。" },
  { name: "read_web_page", label: "讀取網頁", description: "讀取公開網頁的文字並列出圖片。" },
  { name: "list_folder", label: "查看資料夾", description: "列出已開放資料夾中的檔案與子資料夾。" },
  { name: "search_files", label: "搜尋檔案", description: "在已開放的資料夾中依檔名或純文字內容搜尋。" },
  { name: "read_file", label: "讀取檔案", description: "讀取附件或已開放資料夾中的文字、PDF 與 Office 文件。" },
  { name: "write_file", label: "寫入檔案", description: "在允許寫入的資料夾中建立或覆寫整份文字檔。" },
  { name: "edit_file", label: "修改檔案", description: "替換文字檔中指定的段落或字句。" },
  { name: "look_at_picture", label: "看圖片", description: "分析附件或已開放資料夾中的圖片，回答相關問題。" },
  { name: "look_at_screen", label: "看螢幕", description: "每次經你確認後，根據螢幕截圖回答問題。" },
  { name: "run_command", label: "執行指令", description: "在主機指定的資料夾中執行一條指令並傳回輸出。" },
] as const;

export function builtinToolLabel(name: string): string | undefined {
  return BUILTIN_TOOLS.find(tool => tool.name === name)?.label;
}
