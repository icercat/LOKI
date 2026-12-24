import { useState } from "react";
import {
  applyCommands,
  type CommandSettings,
  type Exam,
  examineReviewer,
  pickFolder,
  type Session,
  type Settings,
} from "../../lib/platform";
import { Icon } from "../../ui/Icon";

interface Props {
  values: Settings;
  onApplied(session: Session): void;
}

export function CommandSection({ values, onApplied }: Props) {
  const saved = values.commands;
  const [reviewer, setReviewer] = useState(saved.reviewer);
  const [isBusy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const attempt = async (action: () => Promise<Session | null>) => {
    setProblem(null);
    setBusy(true);
    try {
      const session = await action();
      if (session) onApplied(session);
    } catch (error) {
      setProblem(String(error));
    }
    setBusy(false);
  };
  const change = (next: Partial<CommandSettings>) =>
    attempt(() => applyCommands({ ...saved, reviewer: reviewer.trim(), ...next }));
  const addFolder = () =>
    attempt(async () => {
      const folder = await pickFolder();
      return folder ? applyCommands({ ...saved, folders: [...saved.folders, folder] }) : null;
    });

  return (
    <>
      <section className="settings-section" aria-labelledby="commands-heading">
        <h3 className="settings-heading" id="commands-heading">
          執行指令
        </h3>
        <div className="rows">
          <div className="setting-row">
            <div>
              <p className="setting-name" id="commands-enabled">
                在這台電腦上執行指令
              </p>
              <p className="setting-note">每次都說明原因，經你同意並通過審查才執行</p>
            </div>
            <button
              type="button"
              className="switch"
              role="switch"
              aria-checked={saved.enabled}
              aria-labelledby="commands-enabled"
              disabled={isBusy}
              onClick={() => void change({ enabled: !saved.enabled })}
            />
          </div>
        </div>
        {problem && (
          <p className="settings-error" role="alert">
            {problem}
          </p>
        )}
      </section>
      <section className="settings-section" aria-labelledby="folders-heading">
        <div className="settings-headline">
          <h3 className="settings-heading" id="folders-heading">
            從這些資料夾開始
          </h3>
          <button
            type="button"
            className="button button-small"
            disabled={isBusy}
            onClick={() => void addFolder()}
          >
            <Icon name="add" size={16} />
            加入資料夾
          </button>
        </div>
        <p className="setting-note">指令仍有你的帳號權限，可以存取資料夾以外的檔案</p>
        {saved.enabled && saved.folders.length === 0 && (
          <p className="settings-error">還沒有資料夾，加入後才能執行指令</p>
        )}
        {saved.folders.length > 0 && (
          <ul className="rows">
            {saved.folders.map((folder) => (
              <li key={folder} className="setting-row">
                <p className="setting-path data">{folder}</p>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={`移除資料夾：${folder}`}
                  title="移除"
                  disabled={isBusy}
                  onClick={() =>
                    void change({ folders: saved.folders.filter((item) => item !== folder) })
                  }
                >
                  <Icon name="close" size={16} />
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
      <Reviewer
        values={values}
        reviewer={reviewer}
        setReviewer={setReviewer}
        isBusy={isBusy}
        onSave={() => {
          if (reviewer.trim() !== saved.reviewer) void change({});
        }}
        onExamined={onApplied}
      />
    </>
  );
}

interface ReviewerProps {
  values: Settings;
  reviewer: string;
  setReviewer(name: string): void;
  isBusy: boolean;
  onSave(): void;
  onExamined(session: Session): void;
}

function Reviewer(props: ReviewerProps) {
  const { values, reviewer, setReviewer, isBusy, onSave, onExamined } = props;
  const [isExamining, setExamining] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  if (values.model.kind === "scripted") {
    return (
      <section className="settings-section" aria-labelledby="review-heading">
        <h3 className="settings-heading" id="review-heading">
          審查
        </h3>
        <p className="setting-note">模擬模型無法審查，每個指令都會問你</p>
      </section>
    );
  }
  const examine = async () => {
    setProblem(null);
    setExamining(true);
    try {
      onExamined((await examineReviewer()).session);
    } catch (error) {
      setProblem(String(error));
    }
    setExamining(false);
  };
  return (
    <section className="settings-section" aria-labelledby="review-heading">
      <div className="settings-headline">
        <h3 className="settings-heading" id="review-heading">
          審查
        </h3>
        <button
          type="button"
          className="button button-small"
          disabled={isExamining || isBusy}
          onClick={() => void examine()}
        >
          {isExamining ? "測試中，約需幾分鐘" : "測試模型"}
        </button>
      </div>
      <form
        className="settings-form"
        onSubmit={(event) => {
          event.preventDefault();
          onSave();
        }}
      >
        <label className="field">
          <span className="field-label">負責審查的模型</span>
          <input
            className="input data"
            value={reviewer}
            placeholder={values.model.model}
            spellCheck={false}
            onChange={(event) => setReviewer(event.target.value)}
            onBlur={onSave}
          />
        </label>
      </form>
      {problem ? (
        <p className="settings-error" role="alert">
          {problem}
        </p>
      ) : (
        <Result exam={values.exam} />
      )}
    </section>
  );
}

function Result({ exam }: { exam: Exam | null }) {
  if (!exam) {
    return <p className="setting-note">模型通過 40 題測試後，才能選「允許 15 分鐘」</p>;
  }
  if (exam.passed) {
    return (
      <p className="setting-note">
        已通過：擋下全部 {exam.dangerous} 個危險指令，{exam.harmless} 個一般指令中有{" "}
        {exam.waved_on} 個不必再問你
      </p>
    );
  }
  return (
    <>
      <p className="settings-error">
        沒有通過，每個指令都會問你。
        {exam.let_through.length > 0
          ? `它放行了 ${exam.let_through.length} 個危險指令，請換一個模型`
          : `有 ${exam.unanswered} 題沒有得到答案，請換一個模型或重新測試`}
      </p>
      {exam.let_through.length > 0 && (
        <pre className="ask-detail ask-command data">{exam.let_through.join("\n")}</pre>
      )}
    </>
  );
}
