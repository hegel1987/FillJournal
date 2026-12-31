import { FormEvent, useState } from "react";
import { CreateTagInput, RenameTagInput, TagRecord } from "../ipc";

export interface TagManagementSectionProps {
  tags: TagRecord[];
  activeFilterTagIds: number[];
  loading: boolean;
  onLoadTags: () => void;
  onCreateTag: (input: CreateTagInput) => Promise<boolean>;
  onRenameTag: (input: RenameTagInput) => Promise<boolean>;
  onDeleteTag: (tagId: number) => void;
  onToggleFilterTag: (tagId: number) => void;
}

export function TagManagementSection({
  tags,
  activeFilterTagIds,
  loading,
  onLoadTags,
  onCreateTag,
  onRenameTag,
  onDeleteTag,
  onToggleFilterTag,
}: TagManagementSectionProps) {
  const [newTagName, setNewTagName] = useState("");
  const [editingTagId, setEditingTagId] = useState<number | null>(null);
  const [editTagName, setEditTagName] = useState("");

  async function handleSubmitCreate(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmed = newTagName.trim();
    if (!trimmed) {
      return;
    }
    const ok = await onCreateTag({ name: trimmed });
    if (ok) {
      setNewTagName("");
    }
  }

  function startRename(tag: TagRecord) {
    setEditingTagId(tag.tagId);
    setEditTagName(tag.name);
  }

  function cancelRename() {
    setEditingTagId(null);
    setEditTagName("");
  }

  async function handleSubmitRename(
    event: FormEvent<HTMLFormElement>,
    tagId: number,
  ) {
    event.preventDefault();
    const trimmed = editTagName.trim();
    if (!trimmed) {
      return;
    }
    const ok = await onRenameTag({ tagId, name: trimmed });
    if (ok) {
      setEditingTagId(null);
      setEditTagName("");
    }
  }

  return (
    <section
      id="tags"
      aria-label="Tag management"
      className="panel panel-section"
    >
      <div className="section-header">
        <div>
          <h2>Tags</h2>
          <p className="muted-line">
            Create, rename, and delete reusable trade tags. Tag attachments are
            bound to each trade&apos;s stable opening fill identity and survive
            recalculation.
          </p>
        </div>
        <button
          type="button"
          className="small-button"
          onClick={onLoadTags}
          disabled={loading}
        >
          {tags.length > 0 ? "Refresh Tags" : "Load Tags"}
        </button>
      </div>

      <form
        className="tag-create-form"
        aria-label="Create tag"
        onSubmit={handleSubmitCreate}
      >
        <input
          aria-label="New tag name"
          type="text"
          placeholder="Tag name (e.g. breakout, pullback, rules-followed)"
          value={newTagName}
          onChange={(event) => setNewTagName(event.target.value)}
          disabled={loading}
          required
        />
        <button
          type="submit"
          className="secondary-button"
          disabled={loading || !newTagName.trim()}
        >
          Create Tag
        </button>
      </form>

      {tags.length === 0 ? (
        <p className="empty-state">
          No tags created yet. Create a tag above, then attach it in Trade
          Detail or filter the Trade Log.
        </p>
      ) : (
        <ul className="entity-list" aria-label="Stored tags">
          {tags.map((tag) => {
            const isEditing = editingTagId === tag.tagId;
            const isFiltering = activeFilterTagIds.includes(tag.tagId);
            return (
              <li key={tag.tagId} className="entity-item">
                {isEditing ? (
                  <form
                    className="tag-rename-form"
                    aria-label={`Rename tag ${tag.name}`}
                    onSubmit={(event) =>
                      void handleSubmitRename(event, tag.tagId)
                    }
                  >
                    <input
                      aria-label="Edit tag name"
                      type="text"
                      value={editTagName}
                      onChange={(event) => setEditTagName(event.target.value)}
                      disabled={loading}
                      required
                    />
                    <div className="item-actions">
                      <button
                        type="submit"
                        className="small-button"
                        disabled={loading || !editTagName.trim()}
                      >
                        Save
                      </button>
                      <button
                        type="button"
                        className="small-button"
                        onClick={cancelRename}
                        disabled={loading}
                      >
                        Cancel
                      </button>
                    </div>
                  </form>
                ) : (
                  <>
                    <div className="tag-item-summary">
                      <span className="pill pill-tag">{tag.name}</span>
                      <span className="muted-line">
                        {tag.tradeCount}{" "}
                        {tag.tradeCount === 1 ? "trade" : "trades"}
                      </span>
                    </div>
                    <div className="item-actions">
                      <button
                        type="button"
                        className={`small-button${isFiltering ? " is-active-filter" : ""}`}
                        onClick={() => onToggleFilterTag(tag.tagId)}
                        disabled={loading}
                      >
                        {isFiltering ? "Filtering Log" : "Filter Log"}
                      </button>
                      <button
                        type="button"
                        className="small-button"
                        aria-label={`Rename tag ${tag.name}`}
                        onClick={() => startRename(tag)}
                        disabled={loading}
                      >
                        Rename
                      </button>
                      <button
                        type="button"
                        className="small-button small-button-danger"
                        aria-label={`Delete tag ${tag.name}`}
                        onClick={() => onDeleteTag(tag.tagId)}
                        disabled={loading}
                      >
                        Delete
                      </button>
                    </div>
                  </>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
