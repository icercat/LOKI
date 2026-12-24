import { useHostForms } from "./HostForms";
import { type FileSettings, type Session } from "../../lib/platform";
import { FolderList } from "./FolderList";
import { SwitchRow } from "./SwitchRow";
import { useApply } from "./useApply";

interface Props {
  saved: FileSettings;
  onApplied(session: Session): void;
}

export function FileSection({ saved, onApplied }: Props) {
  const { applyFiles } = useHostForms();
  const { apply, isApplying, problem } = useApply(onApplied);
  return (
    <>
      <section className="settings-section" aria-labelledby="files-heading">
        <h3 className="settings-heading" id="files-heading">
          檔案
        </h3>
        <div className="rows">
          <SwitchRow
            name="可以修改檔案"
            note="每次修改前都會先給你看內容，同意後才寫入"
            isOn={saved.write}
            isDisabled={isApplying}
            onToggle={() => void apply(() => applyFiles({ ...saved, write: !saved.write }))}
          />
        </div>
        {problem && (
          <p className="settings-error" role="alert">
            {problem}
          </p>
        )}
      </section>
      <FolderList
        name="可以讀取的資料夾"
        note="讀取裡面的檔案時不會每次詢問"
        missing={saved.write ? "還沒有資料夾，加入後才能修改檔案" : null}
        folders={saved.folders}
        isBusy={isApplying}
        apply={apply}
        onChange={(folders) => applyFiles({ ...saved, folders })}
      />
    </>
  );
}
